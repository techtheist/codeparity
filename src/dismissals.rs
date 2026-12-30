//! Match individual Markdown references after caching the unfiltered scan.
//! Finding fingerprints group several lines, so they cannot authorize a dismissal.
use crate::{cli::IndexOptions, progress::Progress, review, runtime, scenarios::Repo};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
};

const FILE: &str = ".codeparity/dismissals.toml";
const RULE: &str = "doc-path-missing";
pub const SHORT: usize = 12;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    rule: String,
    file: String,
    target: String,
    id: String,
    reason: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Register {
    version: u8,
    #[serde(default)]
    dismissal: Vec<Entry>,
}

fn load(root: &Path) -> Result<Register> {
    let empty = Register {
        version: 1,
        dismissal: vec![],
    };
    for name in [".codeparity", FILE] {
        let meta = match fs::symlink_metadata(root.join(name)) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(empty),
            result => result?,
        };
        if name == FILE {
            ensure!(
                meta.is_file() && meta.len() <= 4 * 1024 * 1024,
                "expected a regular file up to 4 MiB"
            );
        } else {
            ensure!(meta.is_dir(), "expected a regular directory");
        }
    }
    let data: Register = toml::from_str(&fs::read_to_string(root.join(FILE))?)?;
    ensure!(data.version == 1, "unsupported dismissal version");
    let mut seen = HashSet::new();
    for entry in &data.dismissal {
        ensure!(
            entry.rule == RULE
                && !entry.file.is_empty()
                && !entry.target.is_empty()
                && !entry.reason.trim().is_empty()
                && entry.id.len() == 64
                && entry
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                && seen.insert(&entry.id),
            "invalid or duplicate dismissal"
        );
    }
    Ok(data)
}

fn portable(path: &str) -> String {
    path.replace(std::path::MAIN_SEPARATOR, "/")
}

/// Preserve fields owned by other rules and by the Git and baseline views.
#[derive(Serialize, Deserialize)]
struct Finding {
    subject: String,
    evidence: Vec<EvidenceLocation>,
    #[serde(flatten)]
    fields: serde_json::Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct EvidenceLocation {
    path: String,
    line: usize,
    role: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ambiguous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    dismiss_id: Option<String>,
    #[serde(flatten)]
    fields: serde_json::Map<String, Value>,
}

impl EvidenceLocation {
    fn local(&self) -> bool {
        self.role == "local reference"
    }
}

impl Finding {
    /// The terminal, file groups and SARIF all use the first site as primary.
    fn select_primary(&mut self) -> bool {
        let Some(i) = self.evidence.iter().position(EvidenceLocation::local) else {
            return false;
        };
        self.evidence[..=i].rotate_right(1);
        true
    }
}

// Walk each cited guide once. Line numbers locate the evidence but never enter its ID.
fn identify(repo: &Repo, rows: &mut [Finding]) {
    let mut docs = HashMap::new();
    for row in rows.iter_mut() {
        let target = portable(&row.subject);
        for site in &mut row.evidence {
            if site.local() && !site.ambiguous {
                docs.entry(site.path.clone())
                    .or_insert_with(Vec::new)
                    .push((site.line, target.clone(), site));
            }
        }
    }
    let mut counts = HashMap::new();
    for (path, mut sites) in docs {
        let Some(text) = repo.files.get(Path::new(&path)) else {
            continue;
        };
        let file = portable(&path);
        sites.sort_by_key(|s| s.0);
        let mut sites = sites.into_iter().peekable();
        let mut headings = [const { String::new() }; 6];
        for (number, line) in crate::scenarios::repository::unfenced(text) {
            let trimmed = line.trim_start();
            let rest = trimmed.trim_start_matches('#');
            let depth = trimmed.len() - rest.len();
            if (1..=6).contains(&depth) && rest.starts_with(char::is_whitespace) {
                headings[depth - 1] = runtime::hash(trimmed.as_bytes());
                headings[depth..].fill(String::new());
            }
            while sites.peek().is_some_and(|s| s.0 == number) {
                let (_, target, site) = sites.next().unwrap();
                let key = json!([1, RULE, file, target, headings, line]);
                let id = runtime::hash(key.to_string().as_bytes());
                *counts.entry(id.clone()).or_insert(0usize) += 1;
                site.dismiss_id = Some(id);
            }
            if sites.peek().is_none() {
                break;
            }
        }
    }
    for row in rows {
        for site in &mut row.evidence {
            if site.dismiss_id.as_ref().is_some_and(|id| counts[id] > 1) {
                site.dismiss_id = None;
            }
        }
    }
}

pub fn apply(repo: &Repo, report: &mut Value, raw: bool) -> Result<()> {
    let rows = report["findings"]
        .as_array_mut()
        .context("missing findings")?;
    let mut path_rows: Vec<_> = rows.iter_mut().filter(|row| row["rule"] == RULE).collect();
    let mut findings = path_rows
        .iter_mut()
        .map(|row| serde_json::from_value(row.take()))
        .collect::<Result<Vec<Finding>, _>>()?;
    identify(repo, &mut findings);
    let register = if raw || !repo.in_scope(Path::new(FILE)) {
        Register {
            version: 1,
            dismissal: vec![],
        }
    } else {
        load(&repo.root).context(FILE)?
    };
    let mut entries: HashMap<_, _> = register
        .dismissal
        .iter()
        .map(|e| (e.id.as_str(), e))
        .collect();
    let mut dismissed = Vec::new();
    for (row, mut finding) in path_rows.into_iter().zip(findings) {
        let target = portable(&finding.subject);
        finding.evidence.retain(|site| {
            let Some(entry) = site
                .dismiss_id
                .as_deref()
                .and_then(|id| entries.get(id).copied())
            else {
                return true;
            };
            if target != entry.target || portable(&site.path) != entry.file {
                return true;
            }
            entries.remove(entry.id.as_str());
            dismissed.push(json!({"entry":entry, "line":site.line}));
            false
        });
        if finding.select_primary() {
            *row = serde_json::to_value(finding)?;
        }
    }
    rows.retain(|r| !r.is_null());
    let remaining = rows.len();
    if !entries.is_empty() && report["complete"] == true && report["filtered"] == false {
        report["unused_dismissals"] = json!(
            register
                .dismissal
                .iter()
                .filter(|entry| entries.contains_key(entry.id.as_str()))
                .collect::<Vec<_>>()
        );
    }
    if !dismissed.is_empty() {
        if report["coverage"]["context_findings"].is_null() {
            report["coverage"]["context_findings"] = report["coverage"]["total_findings"].clone();
        }
        report["coverage"]["total_findings"] = json!(remaining);
        report["filtered"] = json!(true);
        report["dismissed"] = Value::Array(dismissed);
    }
    Ok(())
}

pub fn record(
    paths: &runtime::Paths,
    root: &Path,
    ids: &[String],
    reason: &str,
    tracked_only: bool,
    p: &mut Progress,
) -> Result<()> {
    let reason = reason.trim();
    ensure!(!reason.is_empty(), "provide a reason for the dismissal");
    let root = root.canonicalize()?;
    let index = IndexOptions {
        locale: "en".into(),
        tracked_only,
        refresh: true,
    };
    let report = review::run(paths, &root, &index, review::Mode::Preview(0), p, None)?;
    ensure!(
        report["complete"] == true,
        "cannot dismiss references in an incomplete scan"
    );
    let mut register = load(&root).context(FILE)?;
    for id in ids {
        ensure!(
            matches!(id.len(), SHORT | 64) && id.bytes().all(|c| c.is_ascii_hexdigit()),
            "expected a reference ID from codeparity scan"
        );
        let mut matches = report["findings"].as_array().unwrap().iter().flat_map(|f| {
            f["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(move |site| {
                    let key = site["dismiss_id"].as_str()?;
                    key.starts_with(id).then_some((key, f, site))
                })
        });
        let (key, finding, site) = matches
            .next()
            .with_context(|| format!("no active reference for {id}, rescan the working tree"))?;
        ensure!(
            matches.next().is_none(),
            "ambiguous ID {id}, use the full JSON ID"
        );
        ensure!(
            !register.dismissal.iter().any(|e| e.id == key),
            "duplicate dismissal {id}"
        );
        register.dismissal.push(Entry {
            rule: RULE.into(),
            file: portable(site["path"].as_str().unwrap()),
            target: portable(finding["subject"].as_str().unwrap()),
            id: key.to_owned(),
            reason: reason.to_owned(),
        });
    }
    let data = toml::to_string(&register)?;
    ensure!(data.len() <= 4 * 1024 * 1024, "dismissals exceed 4 MiB");
    fs::create_dir_all(root.join(".codeparity"))?;
    runtime::save(&root.join(FILE), data.as_bytes())?;
    println!(
        "Saved {} in {FILE}",
        if ids.len() == 1 {
            "1 dismissal".to_owned()
        } else {
            format!("{} dismissals", ids.len())
        }
    );
    Ok(())
}
