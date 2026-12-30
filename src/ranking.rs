//! Rank bounded evidence pairs without making a judgment. Only target lines are citable.
use crate::scenarios::{Audit, BEHAVIOR, EXIT, FAMILIES, Repo, STRONG};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashSet},
    path::Path,
};

pub type Changes = BTreeMap<String, BTreeSet<usize>>;

pub fn changed_lines(repo: &Repo) -> Option<Changes> {
    let old = repo.old.as_ref()?;
    let mut changes = Changes::new();
    for name in repo.scope["paths"].as_array()? {
        let name = name.as_str()?;
        let hit = changes.entry(name.to_owned()).or_default();
        let Some(text) = source(repo, Path::new(name)) else {
            continue;
        };
        let base = old.join(repo.scope["previous_paths"][name].as_str().unwrap_or(name));
        let before = if base
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 4194304)
        {
            std::fs::read_to_string(base).unwrap_or_default()
        } else {
            String::new()
        };
        let old: Vec<_> = before
            .trim_start_matches('\u{feff}')
            .split('\n')
            .map(str::trim)
            .collect();
        let new: Vec<_> = text.split('\n').map(str::trim).collect();
        if before.is_empty() {
            hit.extend(1..=new.len());
            continue;
        }
        if old == new || old.len() + new.len() > 50000 {
            continue;
        }
        for op in similar::capture_diff_slices(similar::Algorithm::Patience, &old, &new) {
            if op.tag() == similar::DiffTag::Equal {
                continue;
            }
            let range = op.new_range();
            if range.is_empty() {
                hit.insert((range.start + 1).min(new.len()));
            }
            hit.extend(range.map(|i| i + 1));
        }
    }
    Some(changes)
}
fn source<'a>(r: &'a Repo, p: &Path) -> Option<&'a str> {
    r.files
        .get(p)
        .or_else(|| r.auxiliary.get(p))
        .map(String::as_str)
}
fn eligible(s: &str) -> bool {
    (15..=650).contains(&s.chars().count())&&BEHAVIOR.is_match(s)&&!re!(r"(?i)\b(TODO|FIXME|copyright|example|see also|HACK|XXX|workaround|formerly|previously|planned|future work|deprecated)\b").is_match(s)
}
fn number(v: &Value) -> usize {
    v.as_u64().unwrap_or_default() as usize
}
fn ignored(s: &str) -> bool {
    let s = s.trim_start();
    ["//", "#", "/*", "* "].iter().any(|p| s.starts_with(p))
}

/// Dedent only the exact shared whitespace prefix. Tabs and spaces differ.
fn common_indent<'a>(mut lines: impl Iterator<Item = &'a str>) -> usize {
    let Some(first) = lines.next() else { return 0 };
    let mut width = first.len() - first.trim_start_matches([' ', '\t']).len();
    for line in lines {
        if width == 0 {
            break;
        }
        width = first
            .bytes()
            .take(width)
            .zip(line.bytes())
            .take_while(|(a, b)| a == b)
            .count();
    }
    width
}
fn contains(n: usize, note: &Value) -> bool {
    (number(&note["line"])..=number(&note["end_line"])).contains(&n)
}
pub fn candidates(repo: &Repo, a: &Audit, changes: Option<&Changes>) -> Vec<Value> {
    order(collect_candidates(repo, a), changes)
}

/// Retain all eligible local claim sites for snapshot metrics. Only the
/// inference queue is filtered by Git paths and deduplicated by content.
pub fn collect_candidates(repo: &Repo, a: &Audit) -> Vec<(bool, Value)> {
    let mut rows = Vec::new();
    let mut groups = BTreeMap::new();
    let lines: BTreeMap<_, Vec<_>> = repo
        .files
        .iter()
        .chain(&repo.auxiliary)
        .map(|(p, s)| (p.as_path(), s.split('\n').collect()))
        .collect();
    for note in &a.comment_map {
        let target = &note["target"];
        if !target.is_object() {
            continue;
        }
        let key = (
            note["path"].as_str().unwrap(),
            number(&target["line"]),
            number(&target["end_line"]),
            target["symbol"].as_str(),
        );
        groups.entry(key).or_insert_with(Vec::new).push(note);
    }
    for ((path, start, end, symbol), group) in groups {
        let Some(src) = lines.get(Path::new(path)) else {
            continue;
        };
        if start == 0 || end < start || end - start > 55 || end > src.len() {
            continue;
        }
        let comment = group
            .iter()
            .filter_map(|n| n["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if !eligible(&comment) {
            continue;
        }
        let mut code = BTreeMap::new();
        for n in start..=end {
            let mut s = src[n - 1].trim_end();
            for note in &group {
                if contains(n, note) {
                    s = if note["placement"] == "trailing" {
                        s.strip_suffix(note["text"].as_str().unwrap())
                            .unwrap_or(s)
                            .trim_end()
                    } else {
                        ""
                    };
                }
            }
            if !s.is_empty() && !ignored(s) {
                code.insert(n, s);
            }
        }
        if code.is_empty() {
            continue;
        }
        let indent = common_indent(code.values().copied());
        let mut size = 0;
        for line in code.values_mut() {
            *line = &line[indent..];
            size += line.len() + 1;
        }
        if size > 3001 {
            continue;
        }
        let line = number(&group[0]["line"]);
        let mut packet = json!({"path":path,"line":line,"end_line":group.last().unwrap()["end_line"],"symbol":symbol,"comment":comment,"code":code});
        if let Some(&(lo, hi)) = a.review_scopes.get(&(path.into(), line))
            && code.len() <= 2
            && size <= 1901
        {
            let mut context = BTreeMap::new();
            let mut bytes = 0;
            'near: for offset in 1..=10 {
                for n in [start.saturating_sub(offset), end + offset] {
                    if n == 0
                        || n < lo.max(start.saturating_sub(4))
                        || n > hi.min(src.len())
                        || group.iter().any(|note| contains(n, note))
                    {
                        continue;
                    }
                    let line = src[n - 1].trim_end();
                    if line.is_empty() || ignored(line) {
                        continue;
                    }
                    bytes += line.len();
                    if bytes > 1100 {
                        break 'near;
                    }
                    context.insert(n, line);
                }
            }
            if !context.is_empty() {
                packet["context"] = json!(context);
            }
        }
        rows.push((false, packet));
    }
    let mut pairs = a.review_pairs.clone();
    for item in a.items.values().filter(|v| {
        v["kind"] == "review"
            && matches!(
                v["rule"].as_str(),
                Some(
                    "instruction-test-path"
                        | "instruction-step"
                        | "python-export-path"
                        | "script-export-path"
                        | "document-default"
                )
            )
    }) {
        let d = &item["evidence"][0];
        let t = &item["evidence"][1];
        let n = number(&t["line"]);
        pairs.push((
            d["path"].as_str().unwrap().into(),
            number(&d["line"]),
            t["path"].as_str().unwrap().into(),
            n,
            n,
            item["subject"].as_str().unwrap().into(),
        ));
    }
    for (i, (doc, line, path, start, end, symbol)) in pairs.into_iter().enumerate() {
        let lead = i >= a.review_pairs.len();
        let (Some(d), Some(src)) = (lines.get(doc.as_path()), lines.get(path.as_path())) else {
            continue;
        };
        if start == 0
            || end < start
            || end - start > 55
            || line == 0
            || line > d.len()
            || end > src.len()
        {
            continue;
        }
        let claim = d[line - 1].trim();
        if claim.is_empty() || claim.len() > 650 || !lead && !eligible(claim) {
            continue;
        }
        let code: BTreeMap<_, _> = (start..=end)
            .filter_map(|n| {
                let s = src[n - 1];
                (!s.trim().is_empty() && !s.trim_start().starts_with('#')).then_some((n, s))
            })
            .collect();
        if code.is_empty() || code.values().map(|l| l.len() + 1).sum::<usize>() > 3001 {
            continue;
        }
        rows.push((lead,json!({"path":doc,"line":line,"end_line":line,"symbol":symbol,"comment":claim,"code_path":path,"code":code})));
    }
    rows
}
fn words(s: &str) -> BTreeSet<String> {
    let text = re!(r"([a-z])([A-Z])")
        .replace_all(s, "$1 $2")
        .to_lowercase();
    let stop = "the are from with not this returns return when and for that you will only into all one if to of as is in it on be or an by at we no";
    re!(r"[a-z]{2,}")
        .find_iter(&text)
        .map(|m| m.as_str())
        .filter(|w| !stop.split_whitespace().any(|stop| stop == *w))
        .map(str::to_owned)
        .collect()
}
fn nums(s: &str) -> BTreeSet<&str> {
    re!(r"\d+(?:\.\d+)?")
        .find_iter(s)
        .filter(|m| {
            !s[..m.start()]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || "_.#".contains(c))
                && !s[m.end()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .map(|m| m.as_str())
        .collect()
}
pub fn numbered_lines(v: &Value) -> Vec<(usize, &str)> {
    let mut lines: Vec<_> = v
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(n, s)| Some((n.parse().ok()?, s.as_str()?)))
        .collect();
    lines.sort_unstable();
    lines
}
pub fn body(v: &Value) -> String {
    numbered_lines(v)
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join("\n")
}
fn location(p: &Value) -> (&str, &str) {
    let d = p["path"].as_str().unwrap();
    (d, p["code_path"].as_str().unwrap_or(d))
}
fn factors(p: &Value, lead: bool, edits: Option<&Changes>) -> BTreeMap<&'static str, i32> {
    let claim = p["comment"].as_str().unwrap();
    let code = body(&p["code"]);
    let (d, path) = location(p);
    let lower = claim.to_lowercase();
    let cues: BTreeSet<_> = BEHAVIOR.find_iter(&lower).map(|m| m.as_str()).collect();
    let t = words(claim);
    let c = words(&code);
    let related = FAMILIES.iter().any(|f| {
        f.split_whitespace().any(|w| t.contains(w))
            && f.split_whitespace()
                .any(|w| c.contains(w) && !t.contains(w))
    });
    let opposed = [
        ("true", "false"),
        ("accept", "reject"),
        ("enable", "disable"),
        ("allow", "deny"),
        ("keep", "remove"),
        ("before", "after"),
    ]
    .iter()
    .any(|&(a, b)| t.contains(a) && c.contains(b) || t.contains(b) && c.contains(a));
    let numbers = nums(claim);
    let literals = nums(&code);
    let file = Path::new(path);
    let test = file
        .iter()
        .any(|s| matches!(s.to_str(), Some("tests" | "test" | "fixtures")))
        || file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .starts_with("test_")
        || file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .ends_with("_test");
    let mut f=BTreeMap::from([
 ("claim",cues.len().min(3) as i32+2*i32::from(STRONG.iter().any(|w|cues.contains(w)))),
 ("shared_terms",t.intersection(&c).take(3).count() as i32),
 ("related_terms",i32::from(related)),
 ("symbol",2*i32::from(!words(p["symbol"].as_str().unwrap_or_default()).is_disjoint(&t))),
 ("exit",i32::from(EXIT.is_match(&code))),
 ("boundary",4*i32::from(!numbers.is_empty()&&re!(r"(?i)\b(at (least|most)|greater|less|more than|exactly|below|above|minimum|maximum|under|over|limit|inclusive|exclusive)\b").is_match(claim)&&re!(r"[<>]|==|!=").is_match(&code))),
 ("different_numbers",4*i32::from(!literals.is_empty()&&!numbers.is_subset(&literals))),
 ("opposing_terms",3*i32::from(opposed)),("cross_file",3*i32::from(d!=path)),("rule_lead",4*i32::from(lead)),
 ("focused",match p["code"].as_object().unwrap().len(){0..=8=>2,9..=32=>0,_=>-2}),("test_context",-3*i32::from(test))]);
    if let Some(changes) = edits {
        let doc = changes.get(d).is_some_and(|set| {
            set.range(number(&p["line"])..=number(&p["end_line"]))
                .next()
                .is_some()
        });
        let imp = changes.get(path).is_some_and(|set| {
            numbered_lines(&p["code"])
                .iter()
                .any(|(n, _)| set.contains(n))
        });
        f.extend([
            ("edited_claim", 12 * i32::from(doc)),
            ("edited_code", 12 * i32::from(imp)),
            ("one_side_edited", 4 * i32::from(doc != imp)),
        ]);
    }
    f.retain(|_, v| *v != 0);
    f
}
pub fn order(rows: Vec<(bool, Value)>, edits: Option<&Changes>) -> Vec<Value> {
    let mut heap = BinaryHeap::new();
    let mut entries = Vec::new();
    for (lead, p) in rows {
        let (d, path) = location(&p);
        if edits.is_some_and(|e| !e.contains_key(d) && !e.contains_key(path)) {
            continue;
        }
        let f = factors(&p, lead, edits);
        heap.push(Reverse((
            -f.values().sum::<i32>(),
            d.to_owned(),
            number(&p["line"]),
            entries.len(),
        )));
        entries.push((p, f));
    }
    let mut files = BTreeMap::<String, i32>::new();
    let mut symbols = BTreeMap::<_, i32>::new();
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    while let Some(Reverse((neg, doc, line, i))) = heap.pop() {
        let (p, f) = &mut entries[i];
        let (_, path) = location(p);
        let count = files.entry(path.to_owned()).or_default();
        let symbol = p["symbol"].as_str().unwrap_or_default();
        let hits = symbols
            .entry((path.to_owned(), symbol.to_owned()))
            .or_default();
        let penalty = -(*count * 2).min(6)
            - if symbol.is_empty() {
                0
            } else {
                (*hits * 3).min(6)
            };
        if penalty != f.get("diversity").copied().unwrap_or_default() {
            f.insert("diversity", penalty);
            heap.push(Reverse((-f.values().sum::<i32>(), doc, line, i)));
            continue;
        }
        if !seen.insert((
            p["code_path"].clone(),
            p["comment"].clone(),
            body(&p["code"]),
            body(&p["context"]),
        )) {
            continue;
        }
        *count += 1;
        *hits += 1;
        p["rank"] = json!({"score":-neg,"factors":f});
        result.push(p.take());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_indentation_preserves_unshared_whitespace() {
        assert_eq!(common_indent(["\tcall(", "    arg)"].into_iter()), 0);
        assert_eq!(common_indent(["  \tcall(", "    arg)"].into_iter()), 2);
        assert_eq!(common_indent(["\t\tcall(", "\targ)"].into_iter()), 1);
    }
    #[test]
    fn diversify_and_rank_changes() {
        let packet = |path: &str, line: usize| json!({"path":path,"line":line,"end_line":line,"symbol":"allowed","comment":format!("Returns true when count is at least {line}."),"code":{(line+1).to_string():format!("return count >= {line}")}});
        let rows = vec![
            (false, packet("a.py", 1)),
            (false, packet("a.py", 11)),
            (false, packet("b.py", 8)),
            (false, packet("a.py", 1)),
        ];
        let ranked = order(rows.clone(), None);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[1]["path"], "b.py");
        let edited = order(
            rows,
            Some(&Changes::from([("a.py".into(), BTreeSet::from([12]))])),
        );
        assert_eq!(edited[0]["line"], 11);
        assert_eq!(edited[0]["rank"]["factors"]["one_side_edited"], 4);
    }
}
