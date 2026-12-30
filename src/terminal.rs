//! Compact review output. Keep model leads distinct from static findings.
use crate::grouping::{self, entries};
use serde_json::Value;
use std::io::{self, Write};

mod actions;
mod inventory;
mod summary;
use actions::action;
use inventory::inventory;
use summary::{dismissal_summary, group_label, stats};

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
