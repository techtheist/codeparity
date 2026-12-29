//! Resolve line ranges and heading fragments, retaining uncertainty about Markdown renderers.
use super::*;
type Citation<'a> = (&'a str, usize, &'a str, &'a str, usize);
pub fn citations(repo: &Repo) -> Vec<Citation<'_>> {
    lines(repo, None)
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    lines(repo, Some(a));
    let mut cache = HashMap::new();
    let pattern = re!(r"\[[^\[\]\n]{1,160}\]\(((?:[\w./-]+\.md)?)#([a-z][a-z0-9_-]{0,160})\)");
    for (doc, data) in docs(repo) {
        if !data.contains("](") || !data.contains('#') {
            continue;
        }
        let mut callout = false;
        for (i, mut raw) in prose(data) {
            if !raw.starts_with('>') {
                callout = false;
            } else if re!(r"^> +\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]$").is_match(raw) {
                callout = true;
            } else if callout {
                raw = raw.strip_prefix("> ").unwrap_or(raw);
            }
            if !raw.contains("](") || skip(raw) || historical(&pattern.replace_all(raw, "")) {
                continue;
            }
            let line = re!(r"`[^`]*`").replace_all(raw, "");
            for m in pattern.captures_iter(&line) {
                if line[..m.get(0).unwrap().start()].ends_with(['!', '\\']) {
                    continue;
                }
                let Some(path) = (if m[1].is_empty() {
                    Some(doc.to_owned())
                } else {
                    normalize(parent(doc), &m[1])
                }) else {
                    continue;
                };
                let Some(src) = repo.files.get(&path) else {
                    continue;
                };
                let (slugs, uncertain) = cache.entry(path.clone()).or_insert_with(|| anchors(src));
                let Some(first) = slugs.values().min() else {
                    continue;
                };
                let slug = &m[2];
                if *uncertain && !slugs.contains_key(slug) {
                    continue;
                }
                let subject = format!("{}#{slug}", path.display());
                let rule = "doc-heading-reference";
                a.count(rule);
                let cite = site(doc, i, "heading citation");
                if let Some(row) = slugs.get(slug) {
                    link(a, rule, &subject, vec![cite, site(&path, *row, "heading")]);
                } else {
                    review(
                        a,
                        rule,
                        &subject,
                        format!(
                            "Could not resolve {subject} among static Markdown headings. Check for a renamed section or generated anchor."
                        ),
                        vec![cite, site(&path, *first, "target document")],
                        None,
                    );
                }
            }
        }
    }
}
fn skip(s: &str) -> bool {
    s.starts_with("    ") || s.starts_with(['\t', '>']) || s.contains("<!--")
}
/// Yield one-based Markdown lines outside fenced blocks.
pub fn unfenced(src: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut block: Option<&str> = None;
    numbered(src).filter(move |(_, s)| {
        let marker = fence(s).map(|x| x.0);
        if let Some(current) = block {
            if marker.is_some_and(|m| m.starts_with(current) && s.trim() == m) {
                block = None;
            }
            false
        } else {
            block = marker;
            block.is_none()
        }
    })
}
fn lines<'a>(repo: &'a Repo, mut audit: Option<&mut Audit>) -> Vec<Citation<'a>> {
    let mut out = vec![];
    let mut cache = HashMap::new();
    for (doc, src) in docs(repo).filter(|(_, s)| s.contains("#L")) {
        for (i, s) in unfenced(src) {
            if !s.contains("#L") || skip(s) {
                continue;
            }
            let line = re!(r"`[^`]*`").replace_all(s, "…");
            for m in re!(r"\[[^\[\]\n]{1,200}\]\(([-./\w]+)#L([1-9]\d{0,8})(?:-L([1-9]\d{0,8}))?\)")
                .captures_iter(&line)
            {
                if line[..m.get(0).unwrap().start()].ends_with(['!', '\\']) {
                    continue;
                }
                let Some(path) = normalize(parent(doc), &m[1]) else {
                    continue;
                };
                let Some((path, data)) = repo.files.get_key_value(&path) else {
                    continue;
                };
                let Ok(start) = m[2].parse::<usize>() else {
                    continue;
                };
                let end = m
                    .get(3)
                    .and_then(|n| n.as_str().parse().ok())
                    .unwrap_or(start);
                let rows = cache
                    .entry(path)
                    .or_insert_with(|| data.lines().collect::<Vec<_>>());
                if rows.is_empty() || end < start {
                    continue;
                }
                let reason = if end > rows.len() {
                    Some(format!("The file ends at line {}", rows.len()))
                } else if end == start && rows[start - 1].trim().is_empty() {
                    Some("The cited line is blank".to_owned())
                } else if end == start && ext(path) == "md" && fence(rows[start - 1]).is_some() {
                    Some("The cited line is a Markdown code fence".to_owned())
                } else {
                    if start == end {
                        out.push((path_str(doc), i, s, path_str(path), start));
                    }
                    None
                };
                let Some(a) = audit.as_deref_mut() else {
                    continue;
                };
                let mut subject = format!("{}#L{start}", path.display());
                if start != end {
                    subject += &format!("-L{end}");
                }
                let rule = "doc-line-reference";
                a.count(rule);
                let refs = vec![
                    site(doc, i, "line citation"),
                    if end > rows.len() {
                        site(path, rows.len(), "last line")
                    } else {
                        site(path, start, "cited location")
                    },
                ];
                if let Some(reason) = reason {
                    review(
                        a,
                        rule,
                        &subject,
                        format!(
                            "Check {subject} in this snapshot. {reason}. The citation may refer to an earlier revision."
                        ),
                        refs,
                        None,
                    );
                } else {
                    link(a, rule, &subject, refs);
                }
            }
        }
    }
    out
}
fn anchors(data: &str) -> (HashMap<String, usize>, bool) {
    let mut slugs = HashMap::new();
    let mut uncertain = false;
    for (i, s) in unfenced(data) {
        if s.contains("<!--") || re!(r"^ {0,3}(?:={2,}|-{2,})\s*$").is_match(s) {
            uncertain = true;
        }
        if s.contains('<') {
            for m in re!(r#"(?i)\b(?:id|name)\s*=\s*['"]([\w-]+)['"]"#).captures_iter(s) {
                slugs.insert(m[1].to_owned(), i);
            }
        }
        if let Some(m) = re!(r"^ {0,3}#{1,6}[ \t]+(.+)").captures(s) {
            let title = re!(r"\s+#+$").replace(m[1].trim(), "");
            if !title.is_ascii() || !re!(r"^[\w `.:?!,()/-]+$").is_match(&title) {
                uncertain = true;
                continue;
            }
            let slug = re!(r"[^\w -]")
                .replace_all(&title.to_lowercase(), "")
                .replace(' ', "-");
            uncertain |= slugs.contains_key(&slug);
            slugs.entry(slug).or_insert(i);
        }
    }
    (slugs, uncertain)
}
#[test]
fn duplicate_headings_are_uncertain() {
    let (slugs, uncertain) = anchors("# My `Test`\n```\n# Other\n```\n## My test");
    assert!(uncertain);
    assert_eq!(slugs["my-test"], 1);
    assert!(!slugs.contains_key("other"));
}
