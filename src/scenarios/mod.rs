//! Shared, immutable source index and evidence collected by the scenario checks.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use tree_sitter::{Node, Tree};

/// Paths allowed by a Git index. Keep directories separate so a replacement
/// file at a tracked directory's path cannot become a source of evidence.
pub struct Tracked {
    files: BTreeSet<PathBuf>,
    directories: BTreeSet<PathBuf>,
}

impl Tracked {
    pub fn new(files: BTreeSet<PathBuf>) -> Self {
        let directories = files
            .iter()
            .flat_map(|file| file.ancestors().skip(1))
            .map(Path::to_owned)
            .collect();
        Self { files, directories }
    }
}

pub struct Repo {
    tracked: Option<Tracked>,
    pub root: PathBuf,
    pub files: BTreeMap<PathBuf, String>,
    pub auxiliary: BTreeMap<PathBuf, String>,
    pub packages: BTreeMap<PathBuf, Value>,
    pub lockfiles: BTreeMap<PathBuf, String>,
    pub scope_files: BTreeSet<PathBuf>,
    pub trees: BTreeMap<PathBuf, Tree>,
    pub old: Option<PathBuf>,
    pub scope: Value, // null for a working tree, otherwise Git revision metadata
    pub health: bool, // scan/review vs audit
}
#[derive(Default)]
pub struct Audit {
    pub checks: BTreeMap<String, usize>,
    pub skipped: BTreeMap<String, usize>,
    pub recovered: BTreeMap<String, usize>,
    pub items: BTreeMap<String, Value>,
    pub errors: Vec<Value>,
    pub links: Vec<Value>,
    pub comment_stats: BTreeMap<String, usize>,
    pub comment_map: Vec<Value>,
    pub review_pairs: Vec<(PathBuf, usize, PathBuf, usize, usize, String)>,
    pub review_scopes: BTreeMap<(PathBuf, usize), (usize, usize)>,
    pub health: Value,
    pending: Vec<(String, Value, String, String)>,
}
pub fn site(path: impl AsRef<Path>, line: usize, role: &str) -> Value {
    json!({"path":path.as_ref(),"line":line,"role":role})
}
pub fn text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    src.get(node.byte_range()).unwrap_or_default()
}
pub fn row(node: Node<'_>) -> usize {
    node.start_position().row + 1
}
#[macro_export]
macro_rules! re {
    ($expr:expr) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($expr).unwrap());
        &*RE
    }};
}
mod signals;
pub use signals::*;
mod discovery;
pub use discovery::{parse, unique_json};
use sha2::{Digest, Sha256};
pub fn nodes(root: Node<'_>) -> Vec<Node<'_>> {
    let mut result = Vec::new();
    let mut cursor = root.walk();
    loop {
        if cursor.node().is_named() {
            result.push(cursor.node());
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return result;
            }
        }
    }
}
/// Reproduce the audit/1 wire representation, including ASCII escapes for non-ASCII paths.
fn fingerprint(rule: &str, scope: &str, subject: &str) -> String {
    let parts = ["audit/1", rule, scope, subject].map(|s| json!(s).to_string());
    let mut identity = String::new();
    for c in format!("[{}]", parts.join(", ")).chars() {
        if (' '..='~').contains(&c) {
            identity.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                identity.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    format!("{:x}", Sha256::digest(identity))
}
impl Audit {
    pub fn count(&mut self, rule: &str) {
        *self.checks.entry(rule.into()).or_default() += 1;
    }
    pub fn skip(&mut self, reason: &str) {
        *self.skipped.entry(reason.into()).or_default() += 1;
    }
    /// Merge evidence for the same rule, scope and subject under one fingerprint.
    /// Repeated citations therefore count as a single finding in the CI gate.
    #[allow(clippy::too_many_arguments)]
    pub fn finding(
        &mut self,
        rule: &str,
        subject: impl AsRef<str>,
        message: impl AsRef<str>,
        evidence: Vec<Value>,
        kind: &str,
        scope: Option<&Path>,
        suggestion: Option<(&str, &str)>,
    ) {
        let subject = subject.as_ref();
        let path = scope
            .and_then(Path::to_str)
            .map(|s| if s.is_empty() { "." } else { s })
            .unwrap_or_else(|| evidence[0]["path"].as_str().unwrap_or_default());
        let key = fingerprint(rule, path, subject);
        if let Some((before, after)) = suggestion {
            self.pending.push((
                key.clone(),
                evidence[0].clone(),
                before.into(),
                after.into(),
            ));
        }
        let item = self.items.entry(key.clone()).or_insert_with(|| {
            json!({
                "rule": rule,
                "subject": subject,
                "kind": kind,
                "message": message.as_ref(),
                "fingerprint": key,
                "evidence": []
            })
        });
        let refs = item["evidence"].as_array_mut().unwrap();
        for e in evidence {
            // Two mentions on a line share a location. Preserve that ambiguity
            // even when the report groups the evidence under one fingerprint.
            if rule == "doc-path-missing"
                && e["role"] == "local reference"
                && let Some(existing) = refs.iter_mut().find(|old| {
                    old["path"] == e["path"] && old["line"] == e["line"] && old["role"] == e["role"]
                })
            {
                existing["ambiguous"] = json!(true);
            } else if !refs.contains(&e) {
                refs.push(e);
            }
        }
    }
    /// Check that a suggested edit identifies exactly one span in the original source.
    pub fn report(&mut self, repo: &Repo, details: bool) -> Value {
        for (key, loc, before, after) in self.pending.drain(..) {
            let Some(item) = self.items.get_mut(&key) else {
                continue;
            };
            let path = Path::new(loc["path"].as_str().unwrap());
            let line = loc["line"].as_u64().unwrap_or_default() as usize;
            let Some(source) = repo
                .files
                .get(path)
                .and_then(|s| s.split('\n').nth(line.wrapping_sub(1)))
            else {
                continue;
            };
            if before.is_empty()
                || before == after
                || after.chars().any(char::is_control)
                || source.matches(&before).count() != 1
            {
                continue;
            }
            let start = source.split_once(&before).unwrap().0.chars().count() + 1;
            let edit = json!({
                "path": path, "line": line,
                "start_column": start, "end_column": start + before.chars().count(),
                "before": before, "after": after
            });
            if item["suggestions"].is_null() {
                item["suggestions"] = json!([]);
            }
            let suggestions = item["suggestions"].as_array_mut().unwrap();
            if !suggestions.contains(&edit) {
                suggestions.push(edit);
            }
        }
        let mut findings: Vec<_> = self.items.values().cloned().collect();
        findings.sort_by(|a, b| {
            ["kind", "rule", "subject", "fingerprint"]
                .iter()
                .map(|k| a[*k].as_str().cmp(&b[*k].as_str()))
                .find(|v| !v.is_eq())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for item in &mut findings {
            let edit = &item["suggestions"][0];
            if let Some(p) = edit["path"].as_str() {
                let quote = |v: &Value| {
                    let s = v.as_str().unwrap();
                    if s.contains('\'') && !s.contains('"') {
                        format!("{s:?}")
                    } else {
                        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
                    }
                };
                item["message"] = json!(format!(
                    "{} Suggested edit at {p}#{} — replace {} with {}.",
                    item["message"].as_str().unwrap(),
                    edit["line"],
                    quote(&edit["before"]),
                    quote(&edit["after"])
                ));
            }
        }
        let mut files = BTreeMap::new();
        for p in repo.files.keys() {
            *files
                .entry(format!(".{}", p.extension().unwrap().to_string_lossy()))
                .or_insert(0) += 1;
        }
        let mut result = json!({
            "schema": "audit/1",
            "complete": self.errors.is_empty(),
            "errors": self.errors,
            "filtered": false,
            "coverage": {
                "files": files, "skipped": self.skipped, "comments": self.comment_stats,
                "recovered": self.recovered, "comparisons": self.checks,
                "total_findings": self.items.len()
            },
            "findings": findings,
            "links": self.links
        });
        if details {
            result["comment_map"] = json!(self.comment_map);
        }
        result
    }
}

pub mod python;
pub mod repository;
pub mod syntax;

#[cfg(test)]
mod parity;
