//! Build a presentation index. File membership never changes evidence or confidence.
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub struct Entry<'a> {
    pub snapshot: usize,
    pub id: String,
    pub row: &'a Value,
    pub fresh: bool,
}

impl<'a> Entry<'a> {
    /// Keep model leads separate from direct comparisons when ranking the summary.
    pub fn kind(&self) -> &'static str {
        if self.row["label"] == "conflict" {
            "model_lead"
        } else if self.row["kind"] == "disagreement" {
            "disagreement"
        } else {
            "review"
        }
    }

    pub fn rule(&self) -> &'a str {
        self.row["rule"].as_str().unwrap_or("model-lead")
    }

    fn primary(&self) -> &'a Value {
        if self.kind() == "model_lead" {
            &self.row["path"]
        } else {
            &self.row["evidence"][0]["path"]
        }
    }
}

pub struct File<'a> {
    pub snapshot: usize,
    pub path: &'a Value,
    pub scenarios: Vec<Vec<Entry<'a>>>,
}

/// Keep the original assessment positions when filtering model results so
/// checklist IDs still point to the same evidence in the JSON report.
pub fn entries(report: &Value) -> impl Iterator<Item = (String, &Value)> {
    let findings = report["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, f)| (format!("f{}", i + 1), f));
    let leads = report["analysis"]["assessments"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, a)| a["label"] == "conflict")
        .map(|(i, a)| (format!("a{}", i + 1), a));
    findings.chain(leads)
}

/// Order by evidence type, then put new findings first within each type.
/// This ordering affects the summary only, never the finding count.
pub fn ranked(reports: &[Value]) -> Vec<Entry<'_>> {
    let mut all = Vec::new();
    for (i, report) in reports.iter().enumerate() {
        let new: HashSet<_> = report["progress"]["new"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        for (id, row) in entries(report) {
            let fresh = match row["state"].as_str() {
                Some(state) => state == "new",
                None => row["fingerprint"].as_str().is_some_and(|x| new.contains(x)),
            };
            all.push(Entry {
                snapshot: i + 1,
                id,
                row,
                fresh,
            });
        }
    }
    all.sort_by_key(|entry| {
        (
            match entry.kind() {
                "disagreement" => 0,
                "review" => 1,
                _ => 2,
            },
            !entry.fresh,
        )
    });
    all
}

// Preserve order of first appearance. Scope keys by snapshot so different
// commits of the same file cannot be presented as simultaneous findings.
pub fn files<'a>(entries: impl IntoIterator<Item = Entry<'a>>) -> Vec<File<'a>> {
    let mut files = Vec::new();
    let mut paths = HashMap::new();
    let mut scenarios = HashMap::new();
    for entry in entries {
        let path = entry.primary();
        let key = (entry.snapshot, path.as_str().unwrap_or_default());
        let file_index = *paths.entry(key).or_insert_with(|| {
            files.push(File {
                snapshot: entry.snapshot,
                path,
                scenarios: Vec::new(),
            });
            files.len() - 1
        });
        let groups = &mut files[file_index].scenarios;
        let scenario = *scenarios
            .entry((file_index, entry.kind(), entry.rule()))
            .or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
        groups[scenario].push(entry);
    }
    files
}

pub fn index(report: &Value) -> Value {
    let mut groups = Vec::new();
    for file in files(ranked(std::slice::from_ref(report))) {
        let scenarios = file
            .scenarios
            .iter()
            .map(|items| {
                json!({
                    "kind":items[0].kind(), "rule":items[0].rule(),
                    "ids":items.iter().map(|entry|&entry.id).collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        groups.push(json!({"path":file.path,"scenarios":scenarios}));
    }
    Value::Array(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_confidence_snapshots_and_original_assessment_ids_separate() {
        let report = json!({
            "findings": [
                {"kind":"review","rule":"boundary","evidence":[{"path":"guide.md"},{"path":"a.py"}]},
                {"kind":"disagreement","rule":"boundary","evidence":[{"path":"guide.md"}]},
                {"kind":"review","rule":"boundary","evidence":[{"path":"guide.md"}]}
            ],
            "analysis":{"assessments":[
                {"label":"unknown","path":"b.py"},
                {"label":"conflict","path":"guide.md","code_path":"a.py"}
            ]}
        });
        assert_eq!(
            index(&report),
            json!([{"path":"guide.md","scenarios":[
                {"kind":"disagreement","rule":"boundary","ids":["f2"]},
                {"kind":"review","rule":"boundary","ids":["f1","f3"]},
                {"kind":"model_lead","rule":"model-lead","ids":["a2"]}
            ]}])
        );
        let snapshots = [report.clone(), report];
        let groups = files(ranked(&snapshots));
        assert_eq!(groups.len(), 2);
        for (i, group) in groups.iter().enumerate() {
            assert_eq!(group.snapshot, i + 1);
            assert_eq!(group.scenarios.len(), 3);
        }
    }
}
