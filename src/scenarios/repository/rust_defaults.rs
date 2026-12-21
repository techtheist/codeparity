//! Join a documented numeric default, an explicit environment read and an assertion with absent inputs.
use super::*;
use defaults::quantity;
type Tables<'a> = HashMap<&'a str, Vec<(&'a Path, usize, &'a str)>>;
fn tables(repo: &Repo) -> Tables<'_> {
    let mut docs = Tables::new();
    for (p, s) in super::docs(repo) {
        let mut active = false;
        for (i, raw) in numbered(s) {
            if !raw.trim().starts_with('|') {
                active = false;
                continue;
            }
            let mut cells = raw
                .trim()
                .trim_matches('|')
                .split('|')
                .map(|v| v.trim().trim_matches('`'));
            let (Some(key), Some(val)) = (cells.next(), cells.next()) else {
                continue;
            };
            if val.eq_ignore_ascii_case("default") {
                active = matches!(
                    key.to_lowercase().as_str(),
                    "variable" | "environment variable" | "env"
                );
            } else if active && number(val) {
                docs.entry(key).or_default().push((p, i, val));
            }
        }
    }
    docs
}
fn number(s: &str) -> bool {
    re!(r"^-?[0-9]+(?:\.[0-9]+)?$").is_match(s)
}
pub(super) fn attrs(n: Node<'_>, s: &str) -> String {
    std::iter::successors(
        n.prev_named_sibling(),
        tree_sitter::Node::prev_named_sibling,
    )
    .take_while(|v| {
        matches!(
            v.kind(),
            "attribute_item" | "line_comment" | "block_comment"
        )
    })
    .filter(|v| v.kind() == "attribute_item")
    .map(|v| text(v, s))
    .collect()
}
#[derive(Default)]
struct Witnesses<'a> {
    constants: HashMap<&'a str, (&'a str, usize)>,
    assertions: HashMap<(&'a str, usize), Vec<(usize, &'a str)>>,
    functions: HashMap<&'a str, Vec<Vec<(usize, &'a str)>>>,
    reads: Vec<(&'a str, &'a str, usize, usize)>,
}
impl<'a> Witnesses<'a> {
    fn add(&mut self, n: Node<'_>, s: &'a str) {
        let name = value(n, "name", s);
        if n.kind() == "const_item" {
            let v = value(n, "value", s);
            if number(v) {
                self.constants.insert(name, (v, row(n)));
            }
            return;
        }
        let attributes = attrs(n, s);
        let test = re!(r"#\[(?:\w+::)*test\]").is_match(&attributes);
        if test && attributes.contains("#[ignore") {
            return;
        }
        let Some(body) = field(n, "body") else { return };
        let mut pending = vec![body];
        let mut fallbacks = vec![];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "macro_invocation" if test => {
                    let Some(m)=re!(r"^assert_eq!\(\s*(\w+)\(\s*(\w+)((?:\s*,\s*None)*)\s*\)\s*,\s*(-?\d+(?:\.\d+)?)\s*[,)]").captures(text(node,s))else{continue};
                    if &m[2] != "None" {
                        let Some(loop_node) = node
                            .parent()
                            .and_then(|x| x.parent())
                            .and_then(|x| x.parent())
                        else {
                            continue;
                        };
                        if loop_node.kind() != "for_expression"
                            || value(loop_node, "pattern", s) != &m[2]
                            || !re!(r"^\[\s*None\s*[,\]]").is_match(value(loop_node, "value", s))
                        {
                            continue;
                        }
                    }
                    self.assertions
                        .entry((m.get(1).unwrap().as_str(), m[3].matches(',').count() + 1))
                        .or_default()
                        .push((row(node), m.get(4).unwrap().as_str()));
                }
                "let_declaration" if !test && node.parent() == Some(body) => {
                    if let Some(m) = re!(r#"^(?:std::)?env::var\("([A-Z][A-Z0-9_]*)"\)\.ok\(\)$"#)
                        .captures(value(node, "value", s))
                        && let Some(after) = node
                            .next_named_sibling()
                            .filter(|x| x.kind() == "let_declaration")
                        && let Some(call) = re!(r"^(\w+)\((\w+)\.as_deref\(\)(,\s*\w+)?\)$")
                            .captures(value(after, "value", s))
                        && &call[2] == value(node, "pattern", s)
                    {
                        self.reads.push((
                            m.get(1).unwrap().as_str(),
                            call.get(1).unwrap().as_str(),
                            1 + usize::from(call.get(3).is_some()),
                            row(node),
                        ));
                    }
                }
                "call_expression" if !test => {
                    let func = value(node, "function", s);
                    let Some(args) = field(node, "arguments") else {
                        continue;
                    };
                    if func.ends_with(".unwrap_or")
                        && let Some(m) =
                            re!(r"\.unwrap_or\(\s*([A-Z][A-Z_0-9]*|-?\d+(?:\.\d+)?)\s*\)")
                                .captures(text(node, s))
                    {
                        fallbacks.push((row(args), m.get(1).unwrap().as_str()));
                    }
                    if let Some(m) = re!(
                        r#"^\((?:std::)?env::var\("([A-Z][A-Z0-9_]*)"\)\.ok\(\)\.as_deref\(\)\)$"#
                    )
                    .captures(text(args, s))
                    {
                        self.reads
                            .push((m.get(1).unwrap().as_str(), func, 1, row(node)));
                    }
                }
                _ => (),
            }
            if !matches!(node.kind(), "function_item" | "macro_invocation") {
                pending.extend(children(node));
            }
        }
        if !test {
            self.functions.entry(name).or_default().push(fallbacks);
        }
    }
    fn compare(&self, a: &mut Audit, path: &Path, tables: &Tables<'_>) {
        for &(env, helper, arity, read) in &self.reads {
            let Some([fallbacks]) = self.functions.get(helper).map(Vec::as_slice) else {
                continue;
            };
            let &[(line, token)] = fallbacks.as_slice() else {
                continue;
            };
            let (fallback, origin) = self.constants.get(token).copied().unwrap_or((token, line));
            if !number(fallback) {
                continue;
            }
            for &(test, expected) in self.assertions.get(&(helper, arity)).into_iter().flatten() {
                for &(doc, loc, stated) in tables.get(env).into_iter().flatten() {
                    let rule = "rust-default";
                    a.count(rule);
                    let mut refs = vec![
                        site(doc, loc, "documented default"),
                        site(path, read, "environment read"),
                        site(path, line, "fallback"),
                        site(path, test, "assertion with absent inputs"),
                    ];
                    if origin != line {
                        refs.push(site(path, origin, "constant"));
                    }
                    if quantity(stated) != quantity(expected)
                        || quantity(stated) != quantity(fallback)
                    {
                        review(
                            a,
                            rule,
                            env,
                            format!(
                                "{env} documents {stated}. The {helper} test expects {expected} with absent inputs (intermediate fallback {fallback})."
                            ),
                            refs,
                            Some(path),
                        );
                    } else {
                        a.links.push(json!({"rule":rule,"subject":env,"helper":helper,"documented":stated,"fallback":fallback,"expected":expected,"evidence":refs}));
                    }
                }
            }
        }
    }
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let docs = tables(repo);
    if docs.is_empty() {
        return;
    }
    for (path, s, root) in
        sources(repo).filter(|(p, s, _)| ext(p) == "rs" && s.contains("env::var("))
    {
        let mut index = Witnesses::default();
        for n in nodes(root)
            .into_iter()
            .filter(|n| matches!(n.kind(), "const_item" | "function_item"))
        {
            index.add(n, s);
        }
        index.compare(a, path, &docs);
    }
}
#[test]
fn ignore_disabled_tests() {
    let s = "#[test] #[ignore] fn t(){assert_eq!(f(None), 3);}";
    let tree = parse(Path::new("t.rs"), s).unwrap();
    let mut witnesses = Witnesses::default();
    witnesses.add(tree.root_node().named_child(2).unwrap(), s);
    assert!(witnesses.assertions.is_empty());
}
