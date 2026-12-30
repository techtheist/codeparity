use super::*;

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

pub(super) fn inventory(out: &mut impl Write, r: &Value) -> io::Result<()> {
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
