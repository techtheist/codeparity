//! Emit bounded, self-contained evidence packets. Direct test observations remain hints.
use super::*;
fn site(m: &Method, lines: BTreeSet<usize>) -> Value {
    let mut v = m.site();
    let body = m.body.lines().collect::<Vec<_>>();
    v["excerpts"] = json!(
        lines
            .into_iter()
            .filter_map(|n| Some(
                json!({"line":n,"text":body.get(n.checked_sub(m.first)?)?.trim()})
            ))
            .collect::<Vec<_>>()
    );
    v
}

fn lines(rows: &[Value], field: &str, key: &str) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for row in rows {
        out.insert(row[field].as_u64().unwrap() as usize);
        for item in row[key].as_array().into_iter().flatten() {
            out.insert(item["line"].as_u64().unwrap() as usize);
        }
    }
    out
}

pub(super) fn packet(
    q: &Value,
    hits: &rank::Hits<'_>,
    unique: &BTreeMap<&str, usize>,
) -> Option<Value> {
    let m = *hits.code.first()?;
    let candidates = q["proposals"]
        .as_array()?
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !p["condition"].is_null() && !p["outcome"].is_null() && p["overlap"] == false
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return None;
    }
    let doc = json!({"file":q["file"],"lines":q["lines"],"text":q["text"],"source_lines":q["source_lines"]});
    if m.file.ends_with(".py") {
        if unique.get(m.name.as_str()) != Some(&1)
            || m.helpers.is_empty()
            || m.body.chars().count() > 5000
        {
            return None;
        }
        let tests = hits
            .tests
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let checks = t.checks.get(&m.name)?;
                if t.body.chars().count() > 3000 {
                    return None;
                }
                Some(json!({
                    "test_index": i,
                    "file": t.file,
                    "name": t.name,
                    "line": t.first,
                    "text": t.body,
                    "assertion_lines": checks
                }))
            })
            .collect::<Vec<_>>();
        if tests.is_empty() {
            return None;
        }
        return Some(json!({
            "document": doc,
            "implementation": {
                "file": m.file,
                "name": m.name,
                "line": m.first,
                "text": m.body,
                "helpers": m.helpers
            },
            "tests": tests,
            "code_index": 0,
            "reason": "python_imported_result_assertion_and_raising_helper",
            "unresolved": ["document_scope","import_identity","path_reachability","assertion_scope"]
        }));
    }
    if q["owner_line"] != m.line
        || q["file"] != m.file
        || !m
            .returns
            .iter()
            .any(|r| r["guards"].as_array().is_some_and(|v| !v.is_empty()))
    {
        return None;
    }
    let mut indices = vec![];
    let mut proposals = vec![];
    for (i, p) in candidates {
        if re!(r"(?i)\breturns?\b").is_match(p["outcome"]["text"].as_str()?) {
            let mut row = p.clone();
            row.as_object_mut()?.remove("evidence");
            indices.push(i);
            proposals.push(row);
        }
    }
    let mut tests = vec![];
    for (i, t) in hits.tests.iter().enumerate() {
        let observations = m.typed(t).cloned().collect::<Vec<_>>();
        if observations.is_empty() {
            continue;
        }
        let mut packet = site(t, lines(&observations, "call", "checks"));
        packet["observations"] = json!(observations);
        packet["test_index"] = json!(i);
        tests.push(packet);
    }
    if indices.is_empty() || tests.is_empty() {
        return None;
    }
    Some(json!({
        "document": doc,
        "implementation": site(m,lines(&m.returns,"line","guards")),
        "code_index": 0,
        "proposal_indices": indices,
        "proposals": proposals,
        "returns": m.returns,
        "tests": tests,
        "reason": "attached_javadoc_guarded_return_and_asserted_call",
        "unresolved": ["branch_applicability","assertion_scope","receiver_identity"]
    }))
}
