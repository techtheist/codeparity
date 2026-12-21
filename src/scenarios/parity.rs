//! Replay the former engine's generated unit-test repositories. Keep positive links,
//! negative controls, exact evidence, fingerprints and review ranking in the comparison.
use super::*;
#[test]
fn parity() {
    let mut failures = vec![];
    for (i, line) in include_str!("../../eval/fixtures/static-cases.jsonl")
        .lines()
        .enumerate()
    {
        let case: Value = serde_json::from_str(line).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for (name, data) in case["files"].as_object().unwrap() {
            assert!(
                Path::new(name)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            );
            let file = dir.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, data.as_str().unwrap()).unwrap();
        }
        let (repo, mut audit) = crate::inspect(dir.path());
        let mut expected = case["report"].clone();
        let mut actual = audit.report(&repo, expected.get("comment_map").is_some());
        if case.get("packets").is_some() {
            expected["packets"] = case["packets"].clone();
            actual["packets"] = json!(crate::ranking::candidates(&repo, &audit, None));
        }
        // Independent comparisons may run in a different order. Preserve all ordering inside findings.
        for report in [&mut expected, &mut actual] {
            for k in ["comment_map", "links", "errors"] {
                if let Some(rows) = report.get_mut(k).and_then(Value::as_array_mut) {
                    rows.sort_by_cached_key(Value::to_string);
                }
            }
        }
        if actual != expected {
            let diff = expected
                .as_object()
                .unwrap()
                .keys()
                .filter(|k| actual[*k] != expected[*k])
                .collect::<Vec<_>>();
            eprintln!("case {i} {} {diff:?}", case["name"]);
            for k in diff {
                eprintln!("  expected {}\n  received {}", expected[k], actual[k]);
            }
            failures.push(i);
        }
    }
    assert!(failures.is_empty(), "mismatching static cases {failures:?}");
}
