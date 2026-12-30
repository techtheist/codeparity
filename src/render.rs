//! Render the same evidence and stable IDs for humans, CI and code review tools.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn escape(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn html_text(v: &str) -> String {
    escape(v).replace('"', "&quot;").replace('\'', "&#x27;")
}
fn h(v: &Value) -> String {
    html_text(s(v))
}
fn uri(path: &Value) -> String {
    const RESERVED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b'-')
        .remove(b'.')
        .remove(b'~')
        .remove(b'_');
    percent_encoding::utf8_percent_encode(s(path), RESERVED).to_string()
}
/// Keep base-revision evidence out of the current checkout’s inline annotations.
fn location(e: &Value) -> Value {
    if e.get("revision").is_some() {
        return json!({"message":{"text":format!("{} — {}#{}",s(&e["role"]),s(&e["path"]),e["line"])},"properties":{"revision":e["revision"],"path":e["path"],"line":e["line"]}});
    }
    json!({"physicalLocation":{"artifactLocation":{"uri":uri(&e["path"])},"region":{"startLine":e["line"]}},"message":{"text":e["role"]}})
}
fn sarif_run(r: &Value) -> Value {
    let mut rules = BTreeSet::new();
    let mut results = vec![];
    for item in list(&r["findings"]) {
        rules.insert(s(&item["rule"]));
        let refs = list(&item["evidence"]);
        let related: Vec<_> = refs
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, e)| {
                let mut l = location(e);
                l["id"] = json!(i);
                l
            })
            .collect();
        let mut result = json!({"ruleId":item["rule"],"message":{"text":item["message"]},"level":if item["kind"]=="disagreement"{"warning"}else{"note"},"locations":[location(&refs[0])],"relatedLocations":related,"partialFingerprints":{"codeparity/v1":item["fingerprint"]}});
        if let Some(state) = item.get("state") {
            result["baselineState"] = json!(if state == "new" { "new" } else { "unchanged" });
        }
        let mut changes = BTreeMap::new();
        for e in list(&item["suggestions"]) {
            changes.entry(uri(&e["path"])).or_insert_with(Vec::new).push(json!({"deletedRegion":{"startLine":e["line"],"endLine":e["line"],"startColumn":e["start_column"],"endColumn":e["end_column"]},"insertedContent":{"text":e["after"]}}));
        }
        if !changes.is_empty() {
            let edits: Vec<_> = changes
                .into_iter()
                .map(|(uri, spans)| json!({"artifactLocation":{"uri":uri},"replacements":spans}))
                .collect();
            result["fixes"] = json!([{"description":{"text":"Review the suggested replacements."},"artifactChanges":edits}]);
        }
        results.push(result);
    }
    let mut props = json!({"coverage":r["coverage"],"errors":r["errors"]});
    for key in [
        "scope",
        "analysis",
        "file_groups",
        "tracked_only",
        "dismissed",
        "unused_dismissals",
    ] {
        if let Some(value) = r.get(key) {
            props[key] = value.clone();
        }
    }
    let rules: Vec<_> = rules.into_iter().map(|id| json!({"id":id})).collect();
    json!({"tool":{"driver":{"name":"codeparity","rules":rules}},"results":results,"columnKind":"unicodeCodePoints","invocations":[{"executionSuccessful":r["complete"]}],"properties":props})
}
pub fn sarif(reports: &[Value]) -> Value {
    json!({"version":"2.1.0","runs":reports.iter().map(sarif_run).collect::<Vec<_>>()})
}
fn article(id: &str, row: &Value, path: &str) -> String {
    let mut refs = Vec::<(&str, &str, Vec<String>)>::new();
    for e in list(&row["evidence"]) {
        let (file, role) = (s(&e["path"]), s(&e["role"]));
        let n = e["line"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| e["line"].to_string());
        if let Some((_, _, lines)) = refs.iter_mut().find(|(p, r, _)| *p == file && *r == role) {
            if !lines.contains(&n) {
                lines.push(n);
            }
        } else {
            refs.push((file, role, vec![n]));
        }
    }
    let mut locations = String::new();
    for (file, role, lines) in refs {
        let prefix = if file == path {
            "L".into()
        } else {
            format!("{}:", html_text(file))
        };
        locations += &format!(
            r#"<span><small>{}</small> <code>{prefix}{}</code></span>"#,
            html_text(role),
            html_text(&lines.join(","))
        );
    }
    format!(
        r#"<article id="{id}"><div class="row">{locations}<span class="id">{id}</span></div><p>{}</p></article>"#,
        h(&row["message"])
    )
}
fn page(r: &Value) -> String {
    let info = &r["analysis"];
    let files = list(&r["file_groups"]);
    let mut project = h(&r["project"]);
    if let Some(scope) = r.get("scope") {
        project += &format!(
            " · {} · {} changed files",
            h(&scope["head"]),
            scope["changed_files"]
        );
    }
    let mut rows = BTreeMap::new();
    for (i, f) in list(&r["findings"]).iter().enumerate() {
        rows.insert(format!("f{}", i + 1), f.clone());
    }
    let mut others = vec![];
    for (i, a) in list(&info["assessments"]).iter().enumerate() {
        if a["label"] != "conflict" {
            others.push(a);
            continue;
        }
        rows.insert(format!("a{}",i+1),json!({"message":a["reason"],"evidence":[{"path":a["path"],"line":a["line"],"role":"claim"},{"path":a.get("code_path").unwrap_or(&a["path"]),"line":a["code_line"],"role":"code"}]}));
    }
    let status = if r["complete"] == true {
        "Scan complete"
    } else {
        "Scan incomplete"
    };
    let style = include_str!("report.css");
    let mut out = vec![format!(
        r##"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>{project} · CodeParity review</title><style>{style}</style></head><body>
<header><div><svg width="26" height="26" viewBox="0 0 26 26" aria-hidden="true">
<path fill="none" stroke="#72e1bf" stroke-width="3" stroke-linecap="round" d="M19 5a10 10 0 1 0 0 16M12 10h11M12 16h11"/></svg>
<span>CodeParity</span><small>{status}</small></div></header>
<main><div class="kicker">{project}</div><h1>Documentation review</h1>
<div class="stats"><span><b>{}</b> findings &amp; leads</span><span><b>{}</b> files with findings</span></div>"##,
        rows.len(),
        files.len()
    )];
    if r["tracked_only"] == true {
        out.push("<p>Tracked working files only</p>".to_owned());
    }
    if let Some(dismissed) = r["dismissed"].as_array() {
        out.push(format!(
            "<p>Dismissed path references {}</p>",
            dismissed.len()
        ));
    }
    for error in list(&r["errors"]) {
        out.push(format!(
            r#"<p class="alert">{} · {}</p>"#,
            h(&error["path"]),
            h(&error["error"])
        ));
    }
    for file in files {
        let groups = list(&file["scenarios"]);
        let n: usize = groups.iter().map(|g| list(&g["ids"]).len()).sum();
        let open = if files.len() <= 10 { " open" } else { "" };
        out.push(format!(r#"<details class="group"{open}><summary><strong class="grow">{}</strong><span class="count">{n}</span></summary>"#,h(&file["path"])));
        for group in groups {
            let kind = h(&group["kind"]);
            let name = match kind.as_str() {
                "review" => "Review lead",
                "model_lead" => "Model lead",
                _ => "Disagreement",
            };
            let rule = if kind == "model_lead" {
                String::new()
            } else {
                format!("<code>{}</code>", h(&group["rule"]))
            };
            out.push(format!(
                r#"<div class="scenario"><span class="kind {kind}">{name}</span>{rule}</div>"#
            ));
            for id in list(&group["ids"]) {
                let id = s(id);
                if let Some(row) = rows.get(id) {
                    out.push(article(id, row, s(&file["path"])));
                }
            }
        }
        out.push("</details>".into());
    }
    if rows.is_empty() {
        out.push("<p>No findings in the completed checks.</p>".into());
    }
    if !others.is_empty() {
        out.push(format!(r#"<details class="other"><summary><b class="grow">Other assessments ({})</b></summary>"#,others.len()));
        for a in others {
            out.push(format!(
                "<p>{}:{} · {} · {}</p>",
                h(&a["path"]),
                a["line"],
                h(&a["label"]),
                h(&a["reason"])
            ));
        }
        out.push("</details>".into());
    }
    out.push(format!("<footer>Evidence review {} · {} of {} pairs reviewed. Model leads require verification against the cited evidence.</footer></main></body></html>",h(&info["status"]),info["reviewed"],info["eligible"]));
    out.join("\n")
}
pub fn html(reports: &[Value]) -> String {
    if reports.len() == 1 {
        return page(&reports[0]);
    }
    let mut result = String::from("<!doctype html><title>Commit reviews</title>");
    for r in reports {
        result += &format!(
            r#"<iframe sandbox style="width:100%;height:95vh" srcdoc="{}"></iframe>"#,
            html_text(&page(r))
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_keeps_citations_distinct_and_escapes_untrusted_text() {
        let path = "guide<1>.md";
        let evidence = [2, 2, 3].map(|line| json!({"path":path,"line":line,"role":"example"}));
        let report = json!({
            "complete":true, "findings":[{"message":"Inspect the path.","evidence":evidence}],
            "analysis":{"assessments":[
                {"label":"unknown","path":"misc.py","line":6,"reason":"Uncertain."},
                {"label":"conflict","path":path,"line":8,"code_path":"a&b.py",
                 "code_line":"4","reason":"<script>Check interval</script>"}
            ],"reviewed":2,"eligible":2},
            "file_groups":[{"path":path,"scenarios":[
                {"kind":"review","rule":"path","ids":["f1"]},
                {"kind":"model_lead","rule":"model-lead","ids":["a2"]}
            ]}]
        });
        let page = html(&[report]);
        assert_eq!(page.matches("guide&lt;1&gt;.md").count(), 1);
        assert_eq!(page.matches("class=\"scenario\"").count(), 2);
        assert!(page.contains("L2,3") && page.contains("a&amp;b.py:4"));
        assert!(!page.contains("<script>"));
        assert!(page.contains("id=\"a2\"") && !page.contains("id=\"a1\""));
        assert!(page.contains("Other assessments (1)"));
    }
}
