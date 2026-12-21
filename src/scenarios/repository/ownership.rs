//! Track standalone @doc owners and changes in stable, non-overlapping regions across paired snapshots.
use super::*;
#[derive(PartialEq, Eq)]
struct Mark<'a> {
    row: usize,
    target: Option<PathBuf>,
    region: Option<&'a str>,
}
fn markers<'a>(data: &'a str, root: Node<'_>) -> Vec<Mark<'a>> {
    let mut offset = 0;
    let mut out = vec![];
    for (i, line) in numbered(data) {
        let start = offset + line.len() - line.trim_start_matches([' ', '\t']).len();
        offset += line.len() + 1;
        if !line.contains("@doc") {
            continue;
        }
        let raw = line.trim_matches([' ', '\t']);
        let Some(prefix) = re!(r"^(?:#|//[/!]?)\s*@doc\b").find(raw) else {
            continue;
        };
        let Some(n) = root.named_descendant_for_byte_range(start, start + raw.len()) else {
            continue;
        };
        if n.start_byte() != start
            || !matches!(
                n.kind(),
                "line_comment" | "line_outer_doc_comment" | "line_inner_doc_comment" | "comment"
            )
        {
            continue;
        }
        let claim = &raw[prefix.end()..];
        if let Some(m) = re!(r"^\s+([\w./-]+\.md)(?:\s+#([\w-]+))?$").captures(claim)
            && m[1].chars().count() <= 243
            && m.get(2).is_none_or(|v| v.as_str().chars().count() <= 80)
        {
            let path = Path::new(&m[1]);
            if !path.is_absolute()
                && ext(path) == "md"
                && path
                    .iter()
                    .all(|s| s == "." || (!s.to_string_lossy().starts_with('.') && s != "data"))
            {
                out.push(Mark {
                    row: i,
                    target: normalize(Path::new(""), &m[1]),
                    region: m.get(2).map(|x| x.as_str()),
                });
                continue;
            }
        }
        out.push(Mark {
            row: i,
            target: None,
            region: (claim.trim() == "-").then_some("-"),
        });
    }
    out
}
fn regions<'a>(s: &'a str, marks: &[Mark<'_>]) -> Vec<Vec<(usize, &'a str)>> {
    let mut out = vec![vec![]; marks.len() + 1];
    let mut index = 0;
    for (i, line) in numbered(s) {
        if marks.get(index).is_some_and(|m| m.row == i) {
            index += 1;
            continue;
        }
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        out[0].push((i, line));
        if index > 0 {
            out[index].push((i, line));
        }
    }
    out
}
fn diff(old: &[(usize, &str)], new: &[(usize, &str)]) -> Option<usize> {
    for ((_, left), (line, right)) in old.iter().zip(new) {
        if left != right {
            return Some(*line);
        }
    }
    (old.len() != new.len()).then(|| new.get(old.len()).map_or(0, |r| r.0))
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    for (p, s, root) in sources(repo).filter(|(_, s, _)| s.contains("@doc")) {
        let marks = markers(s, root);
        let mut owners = BTreeMap::<_, BTreeMap<_, _>>::new();
        for m in &marks {
            let Some(target) = &m.target else { continue };
            let subject = path_str(target);
            let origin = site(p, m.row, "documentation owner");
            owners
                .entry(target)
                .or_default()
                .entry(m.region.is_some())
                .or_insert_with(|| origin.clone());
            let rule = "doc-owner-target";
            if repo.files.contains_key(target) {
                a.count(rule);
                link(
                    a,
                    rule,
                    subject,
                    vec![origin, site(target, 1, "linked document")],
                );
            } else if state(repo, target) == Some(false) {
                a.count(rule);
                review(
                    a,
                    rule,
                    subject,
                    format!(
                        "The @doc target {subject} does not resolve from the repository root. Check for a move or a generated guide."
                    ),
                    vec![origin],
                    None,
                );
            }
        }
        for (target, refs) in &owners {
            if refs.len() != 2 {
                continue;
            }
            let rule = "doc-owner-mixed";
            a.count(rule);
            let subject = path_str(target);
            review(
                a,
                rule,
                subject,
                format!(
                    "{subject} owns both the entire file and a region. Confirm which changes should prompt a review."
                ),
                refs.values().cloned().collect(),
                None,
            );
        }
        if owners.is_empty()
            || !changed(repo, p)
            || marks
                .iter()
                .any(|m| m.target.is_none() && m.region.is_none())
        {
            continue;
        }
        let Some(old) = before(repo, p).filter(|s| s.contains("@doc")) else {
            continue;
        };
        let Some(tree) = parse(p, &old).filter(|t| !t.root_node().has_error()) else {
            continue;
        };
        let prior = markers(&old, tree.root_node());
        if !prior
            .iter()
            .map(|m| (&m.target, m.region))
            .eq(marks.iter().map(|m| (&m.target, m.region)))
        {
            continue;
        }
        let left = regions(&old, &prior);
        let right = regions(s, &marks);
        let Some(whole) = diff(&left[0], &right[0]) else {
            continue;
        };
        for (i, m) in marks.iter().enumerate() {
            let Some(target) = &m.target else { continue };
            if changed(repo, target)
                || !repo.files.contains_key(target)
                || owners[target].len() != 1
            {
                continue;
            }
            let (subject, line) = if let Some(region) = m.region {
                let Some(line) = diff(&left[i + 1], &right[i + 1]) else {
                    continue;
                };
                (format!("{} #{region}", target.display()), line)
            } else {
                (path_str(target).to_owned(), whole)
            };
            let rule = "doc-owner-change";
            a.count(rule);
            let mut refs = vec![
                site(p, m.row, "documentation owner"),
                site(target, 1, "unchanged document"),
            ];
            if line > 0 {
                refs.push(site(p, line, "affected source region"));
            }
            review(
                a,
                rule,
                &subject,
                format!(
                    "Source linked to {subject} changed while the document stayed unchanged. Review whether the change affects the guide."
                ),
                refs,
                None,
            );
        }
    }
}
#[test]
fn scope_and_stop() {
    let src = "# @doc guide.md #one\nx=1\n# @doc -\ny=2";
    let tree = parse(Path::new("main.py"), src).unwrap();
    let m = markers(src, tree.root_node());
    let lines = regions(src, &m);
    assert_eq!(lines[1], vec![(2, "x=1")]);
    assert_eq!(lines[0].len(), 2);
    assert_eq!(diff(&[(1, "deleted")], &[]), Some(0));
}
