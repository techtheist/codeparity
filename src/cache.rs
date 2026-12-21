//! Expire only known CodeParity artifacts. Never recurse through an arbitrary cache tree.
use crate::runtime::Paths;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

const LOCK: &str = "maintenance.lock";

pub fn reading(paths: &Paths) -> anyhow::Result<File> {
    let guard = paths.open_lock(LOCK)?;
    guard.lock_shared()?;
    Ok(guard)
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn hex(key: &str, length: usize) -> bool {
    key.len() == length && key.bytes().all(|b| b.is_ascii_hexdigit())
}

fn expire(dir: &Path, before: SystemTime, known: impl Fn(&str) -> bool) {
    if !directory(dir) {
        return;
    }
    let Ok(files) = fs::read_dir(dir) else { return };
    for entry in files.flatten() {
        if entry.file_name().to_str().is_some_and(&known)
            && let Ok(metadata) = entry.metadata()
            && metadata.is_file()
            && metadata.modified().is_ok_and(|time| time < before)
        {
            let _guard = if entry.path().extension().is_some_and(|ext| ext == "lock") {
                let Ok(file) = File::open(entry.path()) else {
                    continue;
                };
                if file.try_lock().is_err() {
                    continue;
                }
                Some(file)
            } else {
                None
            };
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn discard_archives(root: &Path, before: SystemTime) {
    if !directory(root) {
        return;
    }
    let mut dir = root.to_owned();
    for part in ["parsers", "tree-sitter-language-pack", "v2.2.0", "bundles"] {
        dir.push(part);
        if !directory(&dir) {
            return;
        }
    }
    expire(&dir, before, |name| {
        name.strip_suffix(".tar.zst")
            .and_then(|s| s.rsplit_once('-'))
            .is_some_and(|(_, digest)| hex(digest, 64))
    });
}

const LEGACY_WORKERS: &[&str] = &[
    "audit.py",
    "agent_checks.py",
    "reference_checks.py",
    "doc_contracts.py",
    "env_usage.py",
    "symbol_history.py",
    "health.py",
    "comment_checks.py",
    "contracts.py",
    "behavior_contracts.py",
    "api_contracts.py",
    "line_refs.py",
    "python_cases.py",
    "python_links.py",
    "digest_checks.py",
    "doc_params.py",
    "entrypoints.py",
    "command_checks.py",
    "runtime_claims.py",
    "repo_defaults.py",
    "repo_paths.py",
    "rust_defaults.py",
    "clap_checks.py",
    "cli_drift.py",
    "cli_coverage.py",
    "config_drift.py",
    "guide_checks.py",
    "sdk_drift.py",
    "doc_ownership.py",
    "readu_checks.py",
    "go_checks.py",
    "task_checks.py",
    "schema_checks.py",
    "syntax_checks.py",
    "describe.py",
    "instruct_probe.py",
    "extract.py",
    "review_adapter.py",
    "ranking.py",
    "laya.py",
    "report_view.py",
    "behavior_signals.py",
    "english.py",
];
fn legacy_workers(root: &Path, before: SystemTime) {
    let dir = root.join("runtime");
    if !directory(&dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(|key| hex(key, 16))
            && entry.file_type().is_ok_and(|ty| ty.is_dir())
        {
            expire(&entry.path(), before, |name| {
                name == "final_review.py" || LEGACY_WORKERS.contains(&name)
            });
            let _ = fs::remove_dir(entry.path());
        }
    }
    let _ = fs::remove_dir(dir);
}

pub fn cleanup(paths: &Paths) {
    let root = &paths.cache;
    if paths.retention_days == 0 || !directory(root) {
        return;
    }
    let age = Duration::from_secs(u64::from(paths.retention_days) * 86_400);
    let Some(before) = SystemTime::now().checked_sub(age) else {
        return;
    };
    // Best effort on startup. Skip rather than delay or disturb another review.
    let Ok(guard) = paths.open_lock(LOCK) else {
        return;
    };
    if guard.try_lock().is_err() {
        return;
    }
    for name in ["reports", "history", "assessments", "merges"] {
        expire(&root.join(name), before, |file| {
            let Some((key, ext)) = file.rsplit_once('.') else {
                return false;
            };
            (ext == "json" || (name == "assessments" && ext == "retry"))
                && (hex(key, 64) || (name == "reports" && hex(key, 128)))
        });
    }
    // Per-project lock files accumulate as temporary checkouts come and go.
    // All current publishers hold a shared maintenance lock. Respect older
    // publishers too if the individual lock is still held.
    expire(root, before, |name| {
        name.strip_prefix("history-")
            .and_then(|s| s.strip_suffix(".lock"))
            .is_some_and(|key| hex(key, 64))
    });
    legacy_workers(root, before);
    if std::env::var_os("CODEPARITY_PARSERS").is_none() {
        discard_archives(root, before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_skips_busy_cache_and_locked_baselines() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = Paths {
            cache: dir.path().to_owned(),
            models: dir.path().join("models"),
            retention_days: 1,
        };
        let name = format!("history-{}.lock", "a".repeat(64));
        let lock = paths.lock(&name)?;
        lock.set_modified(SystemTime::UNIX_EPOCH)?;
        let file = paths.cache.join(&name);
        cleanup(&paths);
        assert!(file.exists());
        drop(lock);
        let review = reading(&paths)?;
        cleanup(&paths);
        assert!(file.exists());
        drop(review);
        cleanup(&paths);
        assert!(!file.exists());
        Ok(())
    }
}
