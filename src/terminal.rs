//! Compact review output. Keep model leads distinct from static findings.
use crate::grouping::{self, entries};
use serde_json::Value;
use std::io::{self, Write};

fn clean(s: &Value) -> String {
    s.as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Surface the final failed attempt even when progress is disabled or redirected.
fn model_failure(analysis: &Value) -> Option<&Value> {
    if analysis["status"] != "unavailable" {
        return None;
    }
    analysis["failures"]
        .as_array()
        .and_then(|rows| rows.last())
        .and_then(|row| row.get("error"))
        .or_else(|| analysis.get("reason"))
}

fn render(out: &mut impl Write, report: &Value) -> io::Result<()> {
    let files: u64 = report["coverage"]["files"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(Value::as_u64)
        .sum();
    let findings = report["findings"].as_array().unwrap();
    let direct = findings
        .iter()
        .filter(|f| f["kind"] == "disagreement")
        .count();
    let a = &report["analysis"];
    if let Some(head) = report["scope"]["head"].as_str() {
        writeln!(
            out,
            "{} · {} changed files · {} indexed",
            head, report["scope"]["changed_files"], report["scope"]["indexed_changes"]
        )?;
    }
    write!(
        out,
        "{} · {files} {} · {direct} direct · {} to review",
        clean(&report["project"]),
        if files == 1 { "file" } else { "files" },
        findings.len() - direct
    )?;
    if a["reason"] == "disabled" {
        writeln!(out, " · rules only")?;
    } else {
        writeln!(
            out,
            " · {} model leads ({}/{} pairs, {})",
            a["model_leads"],
            a["reviewed"],
            a["eligible"],
            clean(&a["status"])
        )?;
    }
    dismissal_summary(out, report)?;
    if let Some(reason) = model_failure(a) {
        writeln!(out, "Model unavailable · {}", clean(reason))?;
    }
    if let Some(covered) = a["covered"].as_u64() {
        writeln!(out, "{covered} covered · {} remaining", a["remaining"])?;
    }
    if report["complete"] != true {
        writeln!(
            out,
            "INCOMPLETE · {} errors · see --format json",
            report["errors"].as_array().map_or(0, Vec::len)
        )?;
    }
    grouped(
        out,
        grouping::files(grouping::ranked(std::slice::from_ref(report))),
        false,
        false,
        true,
    )
}

pub fn print(report: &Value) -> io::Result<()> {
    match render(&mut io::stdout().lock(), report) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

// Escape repository text before inserting it into Markdown. Keep citations on one line.
fn md(value: &Value) -> String {
    let mut result = String::new();
    for ch in clean(value).chars() {
        if matches!(
            ch,
            '\\' | '`' | '*' | '[' | ']' | '<' | '>' | '|' | '~' | '&'
        ) {
            result.push('\\');
        }
        result.push(ch);
    }
    result
}

fn citation(path: &Value, line: &Value) -> String {
    let line = line.as_u64().map_or_else(|| clean(line), |n| n.to_string());
    format!("{}:{line}", md(path))
}

fn place(site: &Value) -> String {
    citation(&site["path"], &site["line"])
}

fn kind(row: &Value) -> &'static str {
    if row["label"] == "conflict" {
        "Model lead"
    } else if row["kind"] == "disagreement" {
        "Direct"
    } else {
        "Review"
    }
}
fn explanation(row: &Value) -> &Value {
    if row["label"] == "conflict" {
        &row["reason"]
    } else {
        &row["message"]
    }
}

fn count(v: &Value) -> usize {
    v.as_array().map_or(0, Vec::len)
}

fn number(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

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

fn group_label(value: &Value) -> &'static str {
    COMBINATIONS
        .iter()
        .find(|(key, _)| value == *key)
        .map_or("Unknown", |(_, name)| name)
}

fn pct(v: &Value) -> Option<f64> {
    let total = number(&v["total"]);
    (total > 0).then(|| 100. * number(&v["matched"]) as f64 / total as f64)
}

fn dismissal_summary(out: &mut impl Write, r: &Value) -> io::Result<()> {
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

fn stats(out: &mut impl Write, r: &Value) -> io::Result<()> {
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

fn action(rule: &str) -> &'static str {
    match rule {
        "doc-link-missing" | "doc-path-missing" | "agent-include-missing" => {
            "Resolve the path from the guide or include base. Check generated targets before updating it."
        }
        "agent-empty-glob" => {
            "Check the workspace root, ignored files and pattern syntax before changing the rule scope."
        }
        "agent-tool-conflict" => {
            "Confirm which tool permissions apply to each client and directory."
        }
        "agent-lockfile" => {
            "Check the workspace lockfile and intended package manager before revising the instruction."
        }
        "cli-undocumented-flag" | "cli-undocumented-subcommand" | "cli-undocumented-value" => {
            "Verify the public CLI surface and update the reference if this list should be complete."
        }
        "guide-http-path" | "http-route-undocumented" => {
            "Check the API version, router mounts and public endpoint list before updating the reference."
        }
        "python-doc-param-missing"
        | "python-doc-return-missing"
        | "python-doc-return-extra"
        | "python-doc-yield-missing"
        | "python-doc-yield-extra"
        | "python-doc-yield-type"
        | "python-doc-raises-missing" => {
            "Check the public signature and reachable outcomes before updating the docstring sections."
        }
        "doc-heading-reference" | "doc-owner-target" => {
            "Check the intended document, anchor and revision. Update the link if the target moved."
        }
        "doc-owner-mixed" | "doc-owner-change" => {
            "Check the annotated source region against the linked guide and confirm which changes need documentation."
        }
        "guide-list-count" => "Count the listed items and check whether the list is complete.",
        "guide-script-path" => {
            "Check the example's working directory and whether a build generates the script."
        }
        "doc-symbol-removed" => {
            "Compare the base declaration with current exports and verify the documented name."
        }
        "agent-instruction-conflict" | "agent-ci-command" => {
            "Confirm the directory, task and intended package manager for each instruction and workflow."
        }
        "env-no-consumer" | "env-detached-reader" => {
            "Check dynamic lookups, other entry points and deployment settings before retiring a key."
        }
        "python-doc-param-type" | "python-doc-return-type" | "python-doc-raises" => {
            "Verify the public contract against the annotations and reachable exceptions."
        }
        "env-template-key" => {
            "Confirm the environment key and its deployment scope. Keep credentials out of the example."
        }
        "runtime-requirement" | "package-manager" => {
            "Check the intended package, build stage and supported versions before aligning the setup instructions."
        }
        "sdk-import" | "sdk-call-kind" | "sdk-call-arity" | "sdk-argument-type" => {
            "Check the SDK version and entry point, then verify the example against the exported declaration."
        }
        "guide-http-method" | "guide-http-status" | "openapi-success-status" => {
            "Verify the deployed route, method and response overrides against the documented request."
        }
        "doc-line-reference" => {
            "Open the destination at the cited revision. Update the line anchor or pin the historical revision."
        }
        "linked-count" => {
            "Recount the named collection in the linked file and correct the stale count or source."
        }
        "comment-param" | "doc-example-keyword" => {
            "Check the current signature and rename or remove the stale parameter in the docs and examples."
        }
        "python-case-result"
        | "python-sentinel-result"
        | "python-case-exception"
        | "python-exception"
        | "document-case-result" => {
            "Replay the cited input, check the intended return or exception and align the test, guide and implementation."
        }
        "comment-condition"
        | "comment-return-boundary"
        | "python-range-endpoint"
        | "python-compound-condition"
        | "python-state-transition" => {
            "Test the distinguishing input and its nearest valid alternative. Confirm the intended guard and update the stale side."
        }
        "python-order"
        | "python-uniqueness"
        | "python-duplicate-keys"
        | "comment-digest-filter" => {
            "Check the promised output with reversed and repeated inputs and add an assertion for the expected result."
        }
        "python-side-effect" => {
            "Check whether the write is reachable. Test the read-only promise against the original input or file."
        }
        "openapi-query-required"
        | "command-optional"
        | "tauri-arguments"
        | "spring-path"
        | "block-output-name"
        | "schema-field-fallback" => {
            "Check how the caller and framework bind this field. Align the declaration and handler, then test the missing-value case."
        }
        "instruction-test-path"
        | "instruction-step"
        | "python-export-path"
        | "script-export-path"
        | "rust-doc-link"
        | "rust-member" => {
            "Resolve the path or symbol from its intended working directory. Update the reference if the move is confirmed."
        }
        "go-test-diagnostic" => {
            "Align the failure message with the guard and check what the failing assertion prints."
        }
        "mise-test-runner"
        | "package-script"
        | "build-target"
        | "rust-command-conflict"
        | "rust-command-requires"
        | "rust-command-choice"
        | "rust-command-range"
        | "rust-command-flag"
        | "rust-command-subcommand"
        | "mise-python-versions"
        | "go-build-example"
        | "cli-flag"
        | "cli-choice"
        | "cli-help-choices"
        | "cli-serve" => {
            "Compare the documented invocation with the registered command and correct the outdated example or task."
        }
        "python-platform-result" | "python-config-precedence" | "overlay-guard" => {
            "Recreate the stated environment and verify the selected branch before changing the guide or implementation."
        }
        "model-lead" => {
            "Inspect both cited passages and confirm a concrete input and scope before accepting the model suggestion."
        }
        _ => {
            "Check the effective value, units and overrides at the cited sites. Align the stale side and add a regression test."
        }
    }
}

// Compact repeated citations without losing a role or a cross-file destination.
fn references(row: &Value, path: &Value, display: fn(&Value) -> String) -> String {
    let mut sites: Vec<(&Value, &str, Vec<String>)> = Vec::new();
    let mut add = |file, role, line: &Value| {
        let line = line.as_u64().map_or_else(|| clean(line), |n| n.to_string());
        if let Some((_, _, lines)) = sites.iter_mut().find(|(p, r, _)| *p == file && *r == role) {
            if !lines.contains(&line) {
                lines.push(line);
            }
        } else {
            sites.push((file, role, vec![line]));
        }
    };
    for e in row["evidence"].as_array().into_iter().flatten() {
        add(&e["path"], e["role"].as_str().unwrap_or(""), &e["line"]);
    }
    if row["label"] == "conflict" {
        add(&row["path"], "claim", &row["line"]);
        add(
            row.get("code_path").unwrap_or(path),
            "code",
            &row["code_line"],
        );
    }
    sites
        .into_iter()
        .map(|(file, role, lines)| {
            let prefix = if file == path {
                "L".to_owned()
            } else {
                format!("{}:", display(file))
            };
            let role = if role.is_empty() {
                String::new()
            } else {
                format!(" ({})", display(&Value::from(role)))
            };
            format!("{prefix}{}{role}", lines.join(","))
        })
        .collect::<Vec<_>>()
        .join(" ↔ ")
}

fn grouped(
    out: &mut impl Write,
    files: Vec<grouping::File<'_>>,
    multi: bool,
    full: bool,
    text: bool,
) -> io::Result<()> {
    let display = if text { clean } else { md };
    let mut model_leads = false;
    for file in files {
        let scope = if multi {
            format!("Snapshot {} · ", file.snapshot)
        } else {
            String::new()
        };
        writeln!(out, "\n{scope}{}", display(file.path))?;
        for scenario in file.scenarios {
            let first = &scenario[0];
            let label = kind(first.row);
            let scenario_name = if first.kind() == "model_lead" {
                model_leads = true;
                label.to_owned()
            } else {
                format!("{label} · {}", display(&first.row["rule"]))
            };
            writeln!(out, "  {scenario_name}")?;
            for entry in &scenario {
                let row = entry.row;
                let check = if full { "[ ] " } else { "" };
                let prefix = if text {
                    String::new()
                } else {
                    format!("s{}-", entry.snapshot)
                };
                let fresh = if entry.fresh { " · New" } else { "" };
                writeln!(
                    out,
                    "    {check}{prefix}{}{fresh}  {} — {}",
                    entry.id,
                    references(row, file.path, display),
                    display(explanation(row))
                )?;
                if full && let Some(fp) = row["fingerprint"].as_str() {
                    writeln!(out, "      ID {fp} · {}", md(&row["subject"]))?;
                }
                for site in row["evidence"].as_array().into_iter().flatten() {
                    if let Some(id) = site["dismiss_id"].as_str() {
                        writeln!(
                            out,
                            "      L{} · dismiss ID {}",
                            site["line"],
                            &id[..crate::dismissals::SHORT]
                        )?;
                    }
                }
            }
            if !text && first.kind() != "model_lead" {
                writeln!(out, "    Next step  {}", action(first.rule()))?;
            }
        }
    }
    if model_leads {
        writeln!(out, "\nNext step for model leads  {}", action("model-lead"))?;
    }
    Ok(())
}

fn sites(row: &Value, key: &str) -> String {
    let refs = row[key]
        .as_array()
        .into_iter()
        .flatten()
        .map(place)
        .collect::<std::collections::BTreeSet<_>>();
    if refs.is_empty() {
        "No link found".into()
    } else {
        refs.into_iter().collect::<Vec<_>>().join(", ")
    }
}

fn inventory(out: &mut impl Write, r: &Value) -> io::Result<()> {
    let h = &r["health"];
    let rows = h["functions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (title, key) in [
        ("Documentation coverage", "docs"),
        ("Test and assertion coverage", "tests"),
        ("Comment coverage", "comments"),
    ] {
        writeln!(out, "\n## {title}")?;
        for row in rows.iter().filter(|row| count(&row[key]) > 0) {
            write!(
                out,
                "{} · {} — {}",
                md(&row["symbol"]),
                place(row),
                sites(row, key)
            )?;
            if key == "tests" {
                write!(out, " · Assertions — {}", sites(row, "assertions"))?;
            }
            writeln!(out)?;
        }
    }
    writeln!(out, "\n## Python helper evidence\n")?;
    writeln!(
        out,
        "{} delegated assertion paths. First example per function and category below. JSON includes every recorded path.",
        count(&h["delegated_assertions"])
    )?;
    for row in rows {
        for (key, label) in [
            ("indirect_assertions", "Indirect assertion"),
            ("indirect_tests", "Helper call"),
        ] {
            if let Some(trace) = row[key].get(0) {
                let chain = trace["via"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(place)
                    .collect::<Vec<_>>()
                    .join(" → ");
                write!(
                    out,
                    "{label} · {} · {} — via {chain} · call {}",
                    md(&row["symbol"]),
                    place(row),
                    place(&trace["call"])
                )?;
                if trace["assertion"].is_object() {
                    write!(out, " · check {}", place(&trace["assertion"]))?;
                }
                writeln!(out)?;
            }
        }
    }
    writeln!(out, "\n## Coverage checklist\n")?;
    let mut gaps = 0;
    for row in rows {
        if row["links"] == "unresolved_name" {
            continue;
        }
        let mut todo = Vec::new();
        if count(&row["docs"]) == 0 {
            todo.push("Document the inputs and observable result.");
        }
        if count(&row["indirect_assertions"]) > 0 && count(&row["assertions"]) == 0 {
            todo.push("Review the helper assertion before adding a direct test.");
        } else if count(&row["tests"]) == 0 {
            todo.push("Check indirect tests or add a focused test.");
        } else if count(&row["assertions"]) == 0 {
            todo.push("Check that the test asserts the outcome.");
        }
        if count(&row["errors"]) > 0 && count(&row["negative"]) == 0 {
            todo.push("Check the error path with a negative test.");
        }
        if row["boundaries"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|b| b["tested"] == false)
        {
            todo.push("Assert the result at the numeric boundary.");
        }
        if todo.is_empty() {
            continue;
        }
        gaps += 1;
        writeln!(
            out,
            "[ ] GAP-{gaps:03}  {} · {} · {}\n  Documentation  {}\n  Tests          {}\n  Suggested check  {}\n",
            group_label(&row["links"]),
            md(&row["symbol"]),
            place(row),
            sites(row, "docs"),
            sites(row, "tests"),
            todo.join(" ")
        )?;
        if count(&row["indirect"]) > 0 {
            writeln!(
                out,
                "  Possible indirect test via {}\n",
                sites(row, "indirect")
            )?;
        }
    }
    writeln!(out, "## Unresolved references")?;
    for site in h["unresolved_comments"].as_array().into_iter().flatten() {
        writeln!(
            out,
            "[ ] {} — Check which statement, if any, owns this comment.",
            place(site)
        )?;
    }
    for row in rows.iter().filter(|row| row["links"] == "unresolved_name") {
        writeln!(
            out,
            "[ ] {} · {} — Resolve the module or owner before treating this as a coverage gap.",
            md(&row["symbol"]),
            place(row)
        )?;
    }
    writeln!(out, "\n## Maintenance notes")?;
    for note in h["hygiene"].as_array().into_iter().flatten() {
        writeln!(
            out,
            "[ ] {} · {} — {}",
            md(&note["rule"]),
            place(note),
            md(&note["message"])
        )?;
    }
    let progress = &r["progress"];
    if ["transitions", "resolved", "changes"]
        .iter()
        .all(|key| count(&progress[key]) == 0)
    {
        return Ok(());
    }
    writeln!(out, "\n## Change review")?;
    for item in r["progress"]["transitions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        writeln!(
            out,
            "{} · {} — {} → {}",
            md(&item["symbol"]),
            place(item),
            group_label(&item["from"]),
            group_label(&item["to"])
        )?;
    }
    for fingerprint in r["progress"]["resolved"].as_array().into_iter().flatten() {
        writeln!(
            out,
            "[ ] Previously detected ID {} — Verify the fix or check whether evidence disappeared.",
            md(fingerprint)
        )?;
    }
    for change in r["progress"]["changes"].as_array().into_iter().flatten() {
        for reason in change["reasons"].as_array().into_iter().flatten() {
            writeln!(
                out,
                "[ ] {} · {} — {}",
                md(&change["symbol"]),
                place(change),
                md(reason)
            )?;
        }
    }
    Ok(())
}

fn report(out: &mut impl Write, reports: &[Value], full: bool, saved: bool) -> io::Result<()> {
    let all = grouping::ranked(reports);
    writeln!(
        out,
        "# {}   Findings · {}",
        md(&reports[0]["project"]),
        all.len()
    )?;
    for (i, r) in reports.iter().enumerate() {
        if reports.len() > 1 {
            writeln!(out, "\n## Snapshot {}\n", i + 1)?;
        }
        stats(out, r)?;
        if full {
            if let Some(key) = r["cache"]["snapshot"].as_str() {
                writeln!(out, "Scan ID {key}")?;
            }
            for e in r["errors"].as_array().into_iter().flatten() {
                writeln!(out, "Scan error · {} — {}", md(&e["path"]), md(&e["error"]))?;
            }
        }
    }
    if !all.is_empty() {
        if !full && all.len() > 10 {
            writeln!(out, "\n## Findings   Top 10 of {}", all.len())?;
        } else {
            writeln!(out, "\n## Findings")?;
        }
        let limit = if full { all.len() } else { 10 };
        grouped(
            out,
            grouping::files(all.into_iter().take(limit)),
            reports.len() > 1,
            full,
            false,
        )?;
    }
    if full {
        for (i, r) in reports.iter().enumerate() {
            if reports.len() > 1 {
                writeln!(out, "\n## Snapshot {} evidence", i + 1)?;
            }
            inventory(out, r)?;
        }
    } else if saved {
        writeln!(out, "\nFull checklist saved.")?;
    } else {
        writeln!(
            out,
            "\nFull report  --full     Save to file  --output report.md"
        )?;
    }
    Ok(())
}

/// Save the complete checklist before printing the short summary. An existing
/// output file is an error so a previous review cannot be overwritten.
pub fn markdown(reports: &[Value], options: &crate::cli::ReportOptions) -> anyhow::Result<()> {
    use anyhow::Context;
    let mut out = io::stdout().lock();
    if let Some(path) = &options.output {
        let mut file = std::io::BufWriter::new(
            {
                let mut create = std::fs::File::options();
                create.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    create.mode(0o600);
                }
                create.open(path)
            }
            .with_context(|| format!("cannot create {} (use a new file)", path.display()))?,
        );
        report(&mut file, reports, true, false)?;
        file.flush()?;
    } else if options.full {
        return Ok(report(&mut out, reports, true, false)?);
    }
    report(&mut out, reports, false, options.output.is_some())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn top_ten_markdown_preserves_full_evidence_and_reports_incomplete_scans() {
        let sample = json!({
            "project":"🌐".repeat(500),"complete":false,"errors":[{"path":"x","error":"bad syntax"}],
            "findings":[{"kind":"disagreement","rule":"linked-count","message":"é".repeat(2000),
                "evidence":[{"path":"a_b.md","line":4}]}],
            "analysis":{"status":"complete","eligible":4,"reviewed":2,
                "assessments":[{"label":"unknown"},{"label":"conflict","reason":"<script>\n## forged",
                   "path":"guide.md","line":5,"code_path":"app.py","code_line":"12"}]}
        });
        let reports = vec![sample; 20];
        let mut top = Vec::new();
        report(&mut top, &reports, false, false).unwrap();
        let text = String::from_utf8(top).unwrap();
        assert!(!text.contains(action("model-lead")));
        assert!(
            text.matches("  Next step  ").count() == 10
                && text.contains("INCOMPLETE")
                && text.contains("Findings · 40")
        );
        let mut buf = Vec::new();
        report(&mut buf, &reports, true, false).unwrap();
        let full = String::from_utf8(buf).unwrap();
        assert_eq!(full.matches(action("model-lead")).count(), 1);
        assert_eq!(full.matches("[ ] ").count(), 40);
        assert!(
            full.contains("a_b.md\n")
                && full.contains("L4")
                && full.contains("app.py:12")
                && full.contains("[ ] s20-a2 ")
        );
        assert!(!full.contains("\n## forged") && !full.contains("[ ] s1-a1 "));
    }

    #[test]
    fn unavailable_model_reports_the_last_error_or_the_planning_reason() {
        let mut sample = json!({
            "complete":true, "findings":[],
            "analysis":{"status":"unavailable","reason":"insufficient memory"}
        });
        let mut text = Vec::new();
        render(&mut text, &sample).unwrap();
        assert!(
            String::from_utf8(text)
                .unwrap()
                .contains("insufficient memory")
        );

        sample["analysis"]["failures"] = json!([
            {"error":"missing GPU"}, {"error":"Set ORT_DYLIB_PATH\n<library>"}
        ]);
        let mut summary = Vec::new();
        stats(&mut summary, &sample).unwrap();
        let message = String::from_utf8(summary).unwrap();
        assert!(message.contains(r"Reason · Set ORT_DYLIB_PATH \<library\>"));
        assert!(!message.contains("missing GPU"));
    }

    #[test]
    fn groups_preserve_original_references_and_escape_untrusted_text() {
        let report = json!({
            "project":"sample","complete":false,"errors":[{}],
            "findings":[{"kind":"disagreement","rule":"default","message":"a\nb",
                          "evidence":[{"path":"src/\u{001b}[2J","line":4}]}],
            "analysis":{"status":"complete","eligible":3,"reviewed":3,"model_leads":2,
                "assessments":[{"label":"unknown"},
                    {"label":"conflict","path":"README","line":2,"code_path":"a.py","code_line":"7","reason":"Check"},
                    {"label":"conflict","path":"b.py","line":5,"code_line":"9","reason":"Check"}]}
        });
        let mut buf = Vec::new();
        render(&mut buf, &report).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(text.contains("INCOMPLETE"));
        assert!(text.contains("README\n  Model lead"));
        assert!(text.contains("a2  L2 (claim) ↔ a.py:7 (code)"));
        assert!(text.contains("a3  L5 (claim) ↔ L9 (code)"));
        assert_eq!(text.matches(action("model-lead")).count(), 1);
        assert!(!text.contains('\x1b'));
        assert!(text.contains("a b"));
    }
}
