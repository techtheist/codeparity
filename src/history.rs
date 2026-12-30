//! Compare complete working-tree scans, independently of the syntax and model caches.
use crate::runtime::{self, Paths};
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn ids(summary: &Value) -> BTreeSet<&str> {
    summary["fingerprints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// Match functions across scans by path and symbol so a line shift preserves their history.
fn identity(row: &Value) -> String {
    runtime::hash(format!("{}\0{}", row["path"], row["symbol"]).as_bytes())
}

/// Save hashes and counts for the next working-tree comparison. When multiple
/// definitions share an identity, suppress per-function comparisons for that key.
fn snapshot(report: &Value) -> Value {
    let health = &report["health"];
    let mut symbols = BTreeMap::new();
    for row in health["functions"].as_array().into_iter().flatten() {
        let id = identity(row);
        let facts = json!([
            row["code_hash"],
            row["docs_hash"],
            row["tests_hash"],
            row["links"]
        ]);
        // Overloaded definitions cannot be paired reliably.
        symbols
            .entry(id)
            .and_modify(|v| *v = Value::Null)
            .or_insert(facts);
    }
    let findings = report["findings"].as_array().unwrap();
    let direct = findings
        .iter()
        .filter(|r| r["kind"] == "disagreement")
        .count();
    json!({"schema":1,"scan":report["cache"]["snapshot"], "metrics":health["metrics"],
           "product_links":health["product_links"], "direct":direct,"review":findings.len()-direct,
           "fingerprints":findings.iter().map(|r|&r["fingerprint"]).collect::<Vec<_>>(),
           "symbols":symbols})
}

/// Track finding fingerprints separately from changes in documentation and test links.
/// A missing fingerprint alone cannot establish that the underlying issue was fixed.
fn compare(report: &mut Value, before: &Value, now: &Value) {
    let old = ids(before);
    let new = ids(now);
    let mut changes = Vec::new();
    let mut transitions = Vec::new();
    for row in report["health"]["functions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let key = identity(row);
        let a = &before["symbols"][&key];
        let b = &now["symbols"][&key];
        if !b.is_array() {
            continue;
        }
        let mut reasons = Vec::new();
        if a.is_array() {
            if a[3] != b[3] {
                transitions.push(
                    json!({"path":row["path"],"line":row["line"],"symbol":row["symbol"],
                                        "from":a[3],"to":b[3]}),
                );
            }
            if a[0] != b[0] {
                if a[1] == b[1] {
                    reasons.push("Code changed with no linked documentation update");
                }
                if a[2] == b[2] {
                    reasons.push("Code changed with no matched test update");
                }
            } else if a[1] != b[1] {
                reasons.push("Documentation changed while code stayed the same");
            }
            if matches!(a[3].as_str(), Some("both" | "test_only"))
                && !matches!(b[3].as_str(), Some("both" | "test_only"))
            {
                reasons.push("Previously matched test no longer linked");
            }
        } else if before["symbols"].get(&key).is_none()
            && row["public"] == true
            && row["docs"].as_array().is_some_and(Vec::is_empty)
        {
            reasons.push("New public function without linked documentation");
        }
        if !reasons.is_empty() {
            changes.push(json!({"path":row["path"],"line":row["line"],"symbol":row["symbol"],"reasons":reasons}));
        }
    }
    report["progress"] = json!({"status":"compared","previous":before["scan"],
        "new":new.difference(&old).collect::<Vec<_>>(),"resolved":old.difference(&new).collect::<Vec<_>>(),
        "unchanged":old.intersection(&new).count(),"changed_combinations":transitions.len(),
        "transitions":transitions,
        "before":{"metrics":before["metrics"],"product_links":before["product_links"],
                  "direct":before["direct"],"review":before["review"]},
        "changes":changes});
}

/// Only complete, unfiltered working-tree reports advance local history.
/// Save after output succeeds so a failed export can be retried against the same history.
pub fn publish(
    paths: &Paths,
    root: &Path,
    reports: &mut [Value],
    emit: impl FnOnce(&[Value]) -> Result<()>,
) -> Result<()> {
    if reports.len() != 1
        || reports[0]["filtered"] == true
        || !reports[0]["scope"].is_null()
        || reports[0]["complete"] != true
    {
        for r in reports.iter_mut() {
            let status = if r["complete"] != true {
                "incomplete"
            } else if !r["scope"].is_null() {
                "revision"
            } else {
                "filtered"
            };
            r["progress"] = json!({"status":status});
        }
        return emit(reports);
    }
    let mut key = runtime::hash(root.canonicalize()?.as_os_str().as_encoded_bytes());
    if reports[0]["tracked_only"] == true {
        key = runtime::hash(format!("tracked-only:{key}").as_bytes());
    }
    let dir = paths.cache.join("history");
    runtime::private(&dir)?;
    let _lock = paths.lock(&format!("history-{key}.lock"))?;
    let file = dir.join(format!("{key}.json"));
    let current = snapshot(&reports[0]);
    if let Some(old) = fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(|v| {
            v["schema"] == current["schema"]
                && v["symbols"].is_object()
                && v["fingerprints"].is_array()
        })
    {
        compare(&mut reports[0], &old, &current);
    } else {
        reports[0]["progress"] = json!({"status":"first"});
    }
    emit(reports)?;
    runtime::save(&file, &serde_json::to_vec(&current)?)
}
