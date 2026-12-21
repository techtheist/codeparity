//! Match numeric defaults and ranges only on simple integer clap fields.
//! Preserve the exact opt-in declaration line and separate help from guides.
use super::*;
#[derive(Clone, Default)]
pub(super) struct Numbers {
    default: Option<(i64, usize)>,
    pub range: Option<(i64, i64, usize)>,
}
impl Numbers {
    pub(super) fn parse(options: &[(String, usize)], ty: &str) -> Self {
        let mut result = Self::default();
        if !matches!(ty, "usize" | "i32" | "u32" | "i64" | "u64") {
            return result;
        }
        let default = re!(r#"^(?:default_value_t=([0-9]{1,18})|default_value="([0-9]{1,18})")$"#);
        let range = re!(
            r"^value_parser=(?:clap::)?value_parser!\((u32|u64|i32|i64)\)\.range\(([0-9]{1,18})\.\.(=?)([0-9]{1,18})\)$"
        );
        for (opt, line) in options {
            if let Some(m) = default.captures(opt) {
                result.default = Some((
                    m.get(1)
                        .or_else(|| m.get(2))
                        .unwrap()
                        .as_str()
                        .parse()
                        .unwrap(),
                    *line,
                ));
            } else if let Some(m) = range.captures(opt)
                && &m[1] == ty
            {
                let low = m[2].parse::<i64>().unwrap();
                let high = m[4].parse::<i64>().unwrap() - i64::from(m[3].is_empty());
                if high >= low {
                    result.range = Some((low, high, *line));
                }
            } else if !matches!(opt.as_str(), "long" | "short") && !opt.starts_with("long=\"") {
                return Self::default();
            }
        }
        result
    }
    pub(super) fn compare(
        &self,
        a: &mut Audit,
        path: &Path,
        flag: &str,
        claim: &str,
        location: Value,
    ) {
        let qualified = re!(
            r"(?i)\b(?:if|when|unless|except|until|only|depending|instead|override|on linux|on windows)\b|\d[.,]\d|--[a-z]"
        );
        if self.default.is_none() && self.range.is_none()
            || historical(claim)
            || qualified.is_match(claim)
        {
            return;
        }
        let facts = [
            (
                "default",
                self.default,
                re!(
                    r"(?i)\bdefaults?(?: value)?(?: to| is| of|:| =)? +`?([0-9]{1,18})`?|\b([0-9]{1,18}) by default\b"
                ),
            ),
            (
                "minimum",
                self.range.map(|(v, _, r)| (v, r)),
                re!(r"(?i)\bmin(?:imum)?(?: value)?(?: is| of|:| =)? +`?([0-9]{1,18})`?"),
            ),
            (
                "maximum",
                self.range.map(|(_, v, r)| (v, r)),
                re!(r"(?i)\bmax(?:imum)?(?: value)?(?: is| of|:| =)? +`?([0-9]{1,18})`?"),
            ),
        ];
        for (prop, value, pattern) in facts {
            let Some((actual, row)) = value else { continue };
            let mut matches = pattern.captures_iter(claim).filter(|m| {
                let tail = &claim[m.get(0).unwrap().end()..];
                m.get(2).is_some() || tail.is_empty() || tail.starts_with(['.', ',', ';', ')', ' '])
            });
            let Some(m) = matches.next().filter(|_| matches.next().is_none()) else {
                continue;
            };
            if re!(r"(?i)^\s*(?:ms|seconds?|minutes?|hours?|[KMGT]i?B|percent)\b")
                .is_match(&claim[m.get(0).unwrap().end()..])
            {
                continue;
            }
            let stated = m
                .get(1)
                .or_else(|| m.get(2))
                .unwrap()
                .as_str()
                .parse::<i64>()
                .unwrap();
            let subject = format!("{flag}/{prop}");
            let rule = if prop == "default" {
                "rust-option-default"
            } else {
                "rust-option-range"
            };
            let refs = vec![location.clone(), site(path, row, &format!("clap {prop}"))];
            a.count(rule);
            if actual == stated {
                a.links
                    .push(json!({"rule":rule,"subject":subject,"value":actual,"evidence":refs}));
            } else {
                let scope = format!(
                    "('{}', '{}', '{}')",
                    path.display(),
                    location["path"].as_str().unwrap(),
                    location["role"].as_str().unwrap()
                );
                a.finding(rule,subject,format!("{flag} has a documented {prop} of {stated}. The clap declaration sets the {prop} to {actual}."),refs,"review",Some(Path::new(&scope)),None);
            }
        }
    }
}

pub(super) fn options(repo: &Repo, a: &mut Audit) {
    let mut fields = HashMap::<String, Vec<_>>::new();
    for (path, root) in roots(repo).filter(|(p, r)| {
        ext(p) == "rs" && !r.0.has_error() && r.1.contains("clap::") && r.1.contains("#[arg(")
    }) {
        for owner in root.walk().filter(|n| n.kind() == "struct_item") {
            let attrs = owner.annotations();
            if attrs.contains("rename_all")
                || attrs.contains("cfg")
                || !re!(r"#\[derive\([^)]*\b(?:Args|Parser)\b").is_match(&attrs)
            {
                continue;
            }
            for field in owner
                .f("body")
                .into_iter()
                .flat_map(N::code)
                .filter(|n| n.kind() == "field_declaration")
            {
                let options = super::options(field);
                let names = long_names(&options, &field.field("name").replace('_', "-"));
                let [flag] = names.as_slice() else { continue };
                let numbers = Numbers::parse(&options, field.field("type"));
                for note in field.attrs().iter().filter(|n| n.s().starts_with("///")) {
                    numbers.compare(
                        a,
                        path,
                        flag,
                        note.s().trim(),
                        site(path, note.row(), "help"),
                    );
                }
                fields
                    .entry(flag.clone())
                    .or_default()
                    .push((path, numbers));
            }
        }
    }
    if fields.is_empty() {
        return;
    }
    for (doc, source) in repo.files.iter().filter(|(p, _)| ext(p) == "md") {
        for (line, raw) in prose(source) {
            let Some(m) = re!(r"^(?:[-*] )?`(--[\w-]+)` (.{1,400}?)(?:\. |$)").captures(raw) else {
                continue;
            };
            let Some([(path, numbers)]) = fields.get(&m[1]).map(Vec::as_slice) else {
                continue;
            };
            let root = path
                .ancestors()
                .skip(1)
                .find(|p| p.ends_with("src"))
                .map(folder)
                .unwrap_or(folder(path));
            if folder(doc) == root || folder(doc) == root.join("docs") {
                numbers.compare(a, path, &m[1], &m[2], site(doc, line, "documentation"));
            }
        }
    }
}

#[test]
fn ranges_keep_the_declared_bounds_and_line() {
    let parse = |range: &str| {
        let arg = format!("value_parser=value_parser!(u32).range({range})");
        Numbers::parse(&[(arg, 7)], "u32").range
    };
    assert_eq!(parse("1..5"), Some((1, 4, 7)));
    assert_eq!(parse("1..=5"), Some((1, 5, 7)));
    assert_eq!(parse("1..1"), None);
    assert_eq!(parse("1..MAX"), None);
}
