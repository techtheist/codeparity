use super::*;

const METRICS: [(&str, &str); 14] = [
    ("documentation", "Documentation"),
    ("matched_tests", "Matched tests"),
    ("assertions", "Assertion hints"),
    ("indirect_assertions", "Indirect assertions"),
    ("combined", "Docs + tests"),
    ("docs_and_assertions", "Docs + assertions"),
    ("comments", "Code comments"),
    ("public_api", "Public API docs"),
    ("behavior", "Behavior descriptions"),
    ("contracts", "Claims compared"),
    ("resolution", "Evidence resolution"),
    ("negative_tests", "Negative test hints"),
    ("boundaries", "Boundary test hints"),
    ("examples", "Usage examples"),
];

const COMBINATIONS: [(&str, &str); 5] = [
    ("both", "Docs + tests"),
    ("doc_only", "Documentation only"),
    ("test_only", "Test links only"),
    ("neither", "Neither found"),
    ("unresolved_name", "Unresolved names"),
];

pub(super) fn group_label(value: &Value) -> &'static str {
    COMBINATIONS
        .iter()
        .find(|(key, _)| value == *key)
        .map_or("Unknown", |(_, name)| name)
}

fn pct(v: &Value) -> Option<f64> {
    let total = number(&v["total"]);
    (total > 0).then(|| 100. * number(&v["matched"]) as f64 / total as f64)
}

pub(super) fn dismissal_summary(out: &mut impl Write, r: &Value) -> io::Result<()> {
    if r["tracked_only"] == true {
        writeln!(out, "Tracked working files only")?;
    }
    let unused = count(&r["unused_dismissals"]);
    if unused > 0 {
        writeln!(
            out,
            "Unused dismissals  {unused} · check .codeparity/dismissals.toml"
        )?;
    }
    let n = count(&r["dismissed"]);
    if n > 0 {
        writeln!(
            out,
            "Dismissed path references  {n} · .codeparity/dismissals.toml"
        )?;
    }
    Ok(())
}

pub(super) fn stats(out: &mut impl Write, r: &Value) -> io::Result<()> {
    let h = &r["health"];
    let a = &r["analysis"];
    let files: u64 = r["coverage"]["files"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(Value::as_u64)
        .sum();
    let direct = entries(r).filter(|(_, x)| kind(x) == "Direct").count();
    let leads = count(&r["findings"]) - direct;
    let model = entries(r).filter(|(_, x)| kind(x) == "Model lead").count();
    writeln!(
        out,
        "Files {files}   Product functions {}   Tests {} ({} ignored)   Support functions {}\n",
        number(&h["product_candidates"]),
        number(&h["tests"]),
        number(&h["ignored_tests"]),
        number(&h["support"])
    )?;
    if let Some(head) = r["scope"]["head"].as_str() {
        writeln!(
            out,
            "Revision {head} · {} changed files · Coverage for the full snapshot, findings for changed files.\n",
            r["scope"]["changed_files"]
        )?;
    }
    if r["complete"] != true {
        writeln!(out, "INCOMPLETE — Partial coverage.\n")?;
    }
    writeln!(out, "## Consistency")?;
    writeln!(
        out,
        "Direct disagreements  {direct:>6}    Recorded agreements  {:>6}",
        number(&h["agreements"])
    )?;
    writeln!(
        out,
        "Review leads          {leads:>6}    Location links       {:>6}",
        number(&h["attachment_links"])
    )?;
    writeln!(
        out,
        "Model leads           {model:>6}    Scan errors          {:>6}",
        count(&r["errors"])
    )?;
    dismissal_summary(out, r)?;
    if a["reason"] != "disabled" {
        writeln!(
            out,
            "\nModel {} · {} of {} eligible pairs reviewed.",
            md(&a["status"]),
            number(&a["reviewed"]),
            number(&a["eligible"])
        )?;
        if a["endpoint"].is_string() && a["model"].is_string() {
            writeln!(out, "{} · {}", md(&a["model"]), md(&a["endpoint"]))?;
        }
        if let Some(new) = a["newly_reviewed"].as_u64() {
            writeln!(
                out,
                "{} new this run · {} cached · {} remaining",
                new,
                number(&a["cache_hits"]),
                number(&a["deferred"])
            )?;
        }
        if let Some(reason) = model_failure(a) {
            writeln!(out, "Reason · {}", md(reason))?;
        }
    }
    if let Some(error) = r["errors"].get(0) {
        writeln!(
            out,
            "\nFirst error · {} — {}",
            md(&error["path"]),
            md(&error["error"])
        )?;
    }
    if !h.is_object() {
        return Ok(());
    }
    writeln!(out, "\n## Evidence coverage")?;
    for (key, title) in METRICS {
        let metric = &h["metrics"][key];
        if let Some(value) = pct(metric) {
            let bars = (value / 5.).round() as usize;
            writeln!(
                out,
                "{title:<23} {}{} {value:>5.1}%   {}/{}",
                "█".repeat(bars),
                "░".repeat(20 - bars),
                metric["matched"],
                metric["total"]
            )?;
        } else {
            writeln!(out, "{title:<23} {:20}    n/a   0/0", "░".repeat(20))?;
        }
    }
    let progress = &r["progress"];
    let compared = progress["status"] == "compared";
    writeln!(out, "\n## Evidence combinations")?;
    writeln!(
        out,
        "{:<23} {:>10} {:>8} {:>8}",
        "Evidence", "Functions", "Share", "Change"
    )?;
    let total = number(&h["product_candidates"]);
    for (key, name) in COMBINATIONS {
        let n = number(&h["product_links"][key]);
        let share = if total > 0 {
            format!("{:.1}%", 100. * n as f64 / total as f64)
        } else {
            "n/a".into()
        };
        let diff = if compared {
            format!(
                "{:+}",
                n as i64 - number(&progress["before"]["product_links"][key]) as i64
            )
        } else {
            "—".into()
        };
        writeln!(out, "{name:<23} {n:>10} {share:>8} {diff:>8}")?;
    }
    let unlinked = number(&h["product_links"]["neither"]);
    let comments = count(&h["unresolved_comments"]);
    let notes = count(&h["hygiene"]);
    if comments + notes > 0 {
        writeln!(out, "\n## Maintenance")?;
        writeln!(out, "Comments without an owner  {comments}")?;
        if notes > 0 {
            let labels = h["maintenance_counts"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, n)| {
                    let label = match key.as_str() {
                        "ignored-test" => "ignored tests",
                        "no-assertion" => "without a recognized assertion",
                        "missing-link" => "missing links",
                        "duplicate-test" => "duplicate tests",
                        "test-expectations" => "different test expectations",
                        "commented-code" => "commented code",
                        "todo" => "TODOs",
                        _ => key,
                    };
                    format!("{n} {label}")
                })
                .collect::<Vec<_>>();
            writeln!(
                out,
                "Maintenance notes          {notes}  ({})",
                labels.join(", ")
            )?;
        }
    }
    writeln!(out, "\n## Changes since previous scan")?;
    match progress["status"].as_str() {
        Some("compared") => {
            let prev = &progress["before"];
            for (name, key, n) in [
                ("Product functions", "functions", total as usize),
                ("Direct disagreements", "direct", direct),
                ("Review leads", "review", leads),
                ("Neither found", "neither", unlinked as usize),
            ] {
                let old = match key {
                    "functions" => number(&prev["metrics"]["documentation"]["total"]),
                    "neither" => number(&prev["product_links"]["neither"]),
                    _ => number(&prev[key]),
                };
                if old == n as u64 {
                    continue;
                }
                writeln!(
                    out,
                    "{name:<23} {old:>6} → {n:>6}   {:+}",
                    n as i64 - old as i64
                )?;
            }
            for (key, title) in METRICS {
                let old = pct(&prev["metrics"][key]);
                let new = pct(&h["metrics"][key]);
                if let (Some(v), Some(w)) = (old, new) {
                    if v != w {
                        let diff = if (w - v).abs() < 0.05 {
                            if w > v {
                                "+<0.05".into()
                            } else {
                                "-<0.05".into()
                            }
                        } else {
                            format!("{:+.1}", w - v)
                        };
                        writeln!(out, "{title:<23} {v:>5.1}% → {w:>5.1}%   {diff} pp")?;
                    }
                } else if old != new {
                    let show = |p: Option<f64>| p.map_or("n/a".into(), |x| format!("{x:.1}%"));
                    writeln!(out, "{title:<23} {:>6} → {:>6}", show(old), show(new))?;
                }
            }
            writeln!(
                out,
                "Static findings   {} new, {} no longer detected, {} unchanged",
                count(&progress["new"]),
                count(&progress["resolved"]),
                progress["unchanged"]
            )?;
            if number(&progress["changed_combinations"]) > 0 || count(&progress["changes"]) > 0 {
                writeln!(
                    out,
                    "Changes in evidence group · {}   Functions to review · {}",
                    progress["changed_combinations"],
                    count(&progress["changes"])
                )?;
            }
            let mut movement = std::collections::BTreeMap::new();
            for item in progress["transitions"].as_array().into_iter().flatten() {
                *movement
                    .entry((group_label(&item["from"]), group_label(&item["to"])))
                    .or_insert(0usize) += 1;
            }
            for ((from, to), amount) in movement {
                writeln!(out, "  {from} → {to} · {amount}")?;
            }
        }
        Some("revision") => writeln!(out, "Revision review. Working-tree baseline unchanged.")?,
        Some("filtered") => writeln!(out, "Filtered scan. Working-tree baseline unchanged.")?,
        Some("incomplete") => writeln!(out, "Incomplete scan. Last complete baseline retained.")?,
        _ => writeln!(out, "First complete scan.")?,
    }
    Ok(())
}
