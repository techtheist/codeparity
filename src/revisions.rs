//! Read immutable Git objects. Never check out a revision or run repository filters.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::TempDir;

#[derive(clap::Args, Default)]
pub struct Revisions {
    /// PR target branch or commit. Compare from its merge base with --head.
    #[arg(long, conflicts_with = "commit")]
    pub base: Option<String>,
    /// PR tip (default HEAD).
    #[arg(long, requires = "base")]
    pub head: Option<String>,
    /// Compare against the first parent. Repeat or comma-separate for independent reports.
    #[arg(long, value_delimiter = ',')]
    pub commit: Vec<String>,
}

pub struct Snapshot {
    _tmp: TempDir,
    pub root: PathBuf,
    pub old: PathBuf,
    pub scope: Value,
}

struct Repo(PathBuf);

pub fn visible_paths(root: &Path) -> Result<std::collections::HashSet<PathBuf>> {
    let paths = Repo(root.to_path_buf()).read(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ])?;
    Ok(String::from_utf8(paths)?
        .split_terminator('\0')
        .map(PathBuf::from)
        .collect())
}

/// Git supplies names only. Read tracked working files through normal discovery,
/// without checkout, clean/smudge filters, or silently widening a failed query.
pub fn tracked_paths(root: &Path) -> Result<codeparity::scenarios::Tracked> {
    let git = Repo(root.to_owned());
    ensure!(
        git.text(&["rev-parse", "--show-prefix"])?.is_empty(),
        "run --tracked-only at the repository root"
    );
    let listing = git.read(&["ls-files", "--cached", "--stage", "-z"])?;
    let mut files = std::collections::BTreeSet::new();
    for entry in std::str::from_utf8(&listing)
        .context("Git paths must be UTF-8")?
        .split_terminator('\0')
    {
        let (info, path) = entry.split_once('\t').context("invalid index entry")?;
        ensure!(
            info.ends_with(" 0"),
            "resolve Git index conflicts before using --tracked-only"
        );
        if info.starts_with("100644 ") || info.starts_with("100755 ") {
            files.insert(PathBuf::from(path));
        }
    }
    Ok(codeparity::scenarios::Tracked::new(files))
}

impl Repo {
    /// Read local Git objects without hooks, lazy fetches or a caller-supplied work tree.
    fn command(&self) -> Command {
        let mut git = Command::new("git");
        git.current_dir(&self.0)
            .args([
                "--no-pager",
                "--no-replace-objects",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "protocol.allow=never",
            ])
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        ] {
            git.env_remove(key);
        }
        git
    }

    /// Preserve raw bytes for commit contents and NUL-delimited path records.
    fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        let out = self
            .command()
            .args(args)
            .output()
            .context("Git is required for revision review")?;
        ensure!(
            out.status.success(),
            "git {} failed. Check local refs and available history. {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(out.stdout)
    }

    /// Decode textual Git metadata and strip trailing whitespace. Use the byte reader for paths.
    fn text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.read(args)?)?.trim_end().to_owned())
    }

    /// Require a commit object so a ref to a tree or blob cannot stand in for a revision.
    fn resolve(&self, rev: &str) -> Result<String> {
        ensure!(!rev.is_empty() && !rev.starts_with('-'), "invalid revision");
        self.text(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{rev}^{{commit}}"),
        ])
    }

    fn changes(&self, base: Option<&str>, head: &str) -> Result<BTreeMap<String, String>> {
        let mut args = vec![
            "diff-tree",
            "--no-commit-id",
            "--no-ext-diff",
            "--no-textconv",
            "-r",
            "-M",
            "-z",
            "--name-status",
        ];
        args.push(base.unwrap_or("--root"));
        args.extend([head, "--"]);
        let raw = self.read(&args)?;
        let mut fields = std::str::from_utf8(&raw)
            .context("Git paths must be UTF-8")?
            .split_terminator('\0');
        let mut changes = BTreeMap::new();
        while let Some(status) = fields.next() {
            let old = fields.next().context("missing Git path")?;
            let path = if status.starts_with('R') {
                fields.next().context("missing rename target")?
            } else {
                old
            };
            changes.insert(
                path.to_string(),
                if status == "A" {
                    String::new()
                } else {
                    old.to_string()
                },
            );
        }
        Ok(changes)
    }

    fn extract(
        &self,
        rev: &str,
        dest: &Path,
        selected: Option<&BTreeMap<&str, &str>>,
    ) -> Result<()> {
        let listing = self.read(&["ls-tree", "-rlz", "--full-tree", rev])?;
        let mut files = Vec::new();
        let mut bytes = 0u64;
        for entry in std::str::from_utf8(&listing)
            .context("Git paths must be UTF-8")?
            .split_terminator('\0')
        {
            let (info, name) = entry.split_once('\t').context("invalid Git entry")?;
            let Some(path) = selected.map_or(Some(name), |map| map.get(name).copied()) else {
                continue;
            };
            let mut parts = info.split_whitespace();
            if !matches!(parts.next(), Some("100644" | "100755")) || parts.next() != Some("blob") {
                continue;
            }
            let oid = parts.next().context("missing blob id")?;
            let size = parts.next().context("missing blob size")?.parse::<u64>()?;
            ensure!(
                Path::new(path)
                    .components()
                    .all(|c| matches!(c, Component::Normal(s) if !s.eq_ignore_ascii_case(".git"))),
                "unsafe Git path"
            );
            if size <= 4 * 1024 * 1024 {
                bytes += size;
            }
            ensure!(
                bytes <= 512 * 1024 * 1024 && files.len() < 150_000,
                "Git snapshot exceeds 512 MiB or 150,000 files"
            );
            files.push((oid, size, dest.join(path)));
        }
        fs::create_dir_all(dest)?;
        let mut child = self
            .command()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let result = (|| -> Result<()> {
            let mut input = child.stdin.take().unwrap();
            let mut reader = BufReader::new(child.stdout.take().unwrap());
            for (oid, size, path) in files {
                fs::create_dir_all(path.parent().unwrap())?;
                let mut output = fs::File::create_new(&path)
                    .with_context(|| format!("cannot create snapshot entry {}", path.display()))?;
                if size > 4 * 1024 * 1024 {
                    // Sparse marker preserves the scanner's normal oversize exclusion.
                    output.set_len(4 * 1024 * 1024 + 1)?;
                    continue;
                }
                writeln!(input, "{oid}")?;
                let mut header = String::new();
                reader.read_line(&mut header)?;
                ensure!(
                    header == format!("{oid} blob {size}\n"),
                    "missing Git blob {oid}"
                );
                ensure!(
                    io::copy(&mut reader.by_ref().take(size), &mut output)? == size,
                    "truncated Git blob"
                );
                let mut end = [0];
                reader.read_exact(&mut end)?;
                ensure!(end == *b"\n", "invalid Git blob framing");
            }
            Ok(())
        })();
        let status = child.wait()?;
        result?;
        ensure!(status.success(), "git cat-file failed");
        Ok(())
    }
}

impl Revisions {
    /// Extract the full tip for repository-wide evidence and the changed base files
    /// for historical checks. The temporary checkout lives as long as the returned snapshot.
    pub fn snapshot(&self, root: &Path, commit: Option<&str>) -> Result<Snapshot> {
        let repo = Repo(root.canonicalize()?);
        ensure!(
            repo.text(&["rev-parse", "--show-prefix"])?.is_empty(),
            "run revision review at the repository root"
        );
        let head = repo.resolve(commit.or(self.head.as_deref()).unwrap_or("HEAD"))?;
        let base = if let Some(target) = &self.base {
            Some(repo.text(&["merge-base", &repo.resolve(target)?, &head])?)
        } else {
            // Reading the object distinguishes a genuine root from a shallow boundary.
            let raw = repo.read(&["cat-file", "commit", &head])?;
            String::from_utf8_lossy(&raw)
                .lines()
                .take_while(|s| !s.is_empty())
                .find_map(|s| s.strip_prefix("parent ").map(str::to_owned))
        };
        let changes = repo.changes(base.as_deref(), &head)?;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?.join("tip");
        let old = tmp.path().join("original");
        repo.extract(&head, &root, None)?;
        if let Some(rev) = &base {
            let names = changes
                .iter()
                .filter(|(_, old)| !old.is_empty())
                .map(|(_, old)| (old.as_str(), old.as_str()))
                .collect();
            repo.extract(rev, &old, Some(&names))?;
        }
        let previous_paths: BTreeMap<_, _> = changes
            .iter()
            .filter(|(new, old)| !old.is_empty() && new != old)
            .collect();
        let scope = json!({"kind":if commit.is_some() {"commit"} else {"pull_request"},
            "head":head,"base":base,"paths":changes.keys().collect::<Vec<_>>(),
            "previous_paths":previous_paths});
        Ok(Snapshot {
            _tmp: tmp,
            root,
            old,
            scope,
        })
    }
}
