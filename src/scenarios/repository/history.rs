//! Pair surviving Markdown tokens with unique declarations lost between Git snapshots.
//! A surviving mention blocks the lead. Rename suggestions require an identical declaration except for its name.
use super::*;
use sha2::{Digest, Sha256};
fn references(s: &str) -> Vec<(String, usize, &str)> {
    let mut out = vec![];
    for (i, line, shell) in contents(s, false, false) {
        if shell || line.len() > 2048 {
            continue;
        }
        for m in re!(r"`((?:[A-Za-z_]\w*(?:[.]|::))*[A-Za-z_]\w{2,})(\(\))?`").captures_iter(line) {
            let span = m.get(0).unwrap();
            if line[..span.start()].ends_with('`') || line[span.end()..].starts_with('`') {
                continue;
            }
            let name = m[1].replace("::", ".");
            if m.get(2).is_some()
                || name.contains(['.', '_'])
                || name.bytes().any(|c| c.is_ascii_uppercase())
            {
                out.push((name, i, span.as_str()));
            }
        }
    }
    out
}
fn eligible(p: &Path) -> bool {
    !re!(r"^test_|_test$|Tests?$|[.]spec$|[.]test$").is_match(stem(p))
        && p.iter()
            .all(|part| !part.to_string_lossy().starts_with('.'))
        && !parent(p).iter().any(|s| {
            matches!(
                s.to_str(),
                Some(
                    "test"
                        | "tests"
                        | "__tests__"
                        | "testing"
                        | "spec"
                        | "specs"
                        | "example"
                        | "examples"
                        | "research"
                        | "eval"
                        | "benches"
                        | "benchmarks"
                        | "scripts"
                        | "tools"
                        | "fixtures"
                        | "experiments"
                        | "migrations"
                        | "demo"
                        | "demos"
                        | "samples"
                        | "docs"
                        | "generated"
                        | "__fixtures__"
                        | "testdata"
                        | "data"
                        | "vendor"
                        | "third_party"
                        | "node_modules"
                        | "dist"
                        | "build"
                        | "target"
                )
            )
        })
}
fn rust_test(n: Node<'_>, s: &str) -> bool {
    re!(r"#\[\s*(?:cfg\s*\(\s*test\s*\)|(?:\w+::)*test)\s*\]").is_match(&rust_defaults::attrs(n, s))
}
fn declared(n: Node<'_>, lang: &str) -> bool {
    match lang {
        "python" => matches!(n.kind(), "function_definition" | "class_definition"),
        "rust" => matches!(
            n.kind(),
            "function_item" | "struct_item" | "enum_item" | "trait_item"
        ),
        "java" => matches!(
            n.kind(),
            "method_declaration" | "class_declaration" | "interface_declaration"
        ),
        "go" => matches!(
            n.kind(),
            "function_declaration" | "method_declaration" | "type_spec"
        ),
        _ => {
            matches!(
                n.kind(),
                "function_declaration" | "class_declaration" | "method_definition"
            ) || (lang == "typescript" && n.kind() == "interface_declaration")
                || (n.kind() == "variable_declarator"
                    && field(n, "name").is_some_and(|x| x.kind() == "identifier")
                    && field(n, "value").is_some_and(|x| {
                        matches!(x.kind(), "arrow_function" | "function_expression")
                    }))
        }
    }
}
#[derive(Clone)]
struct Declaration {
    symbol: String,
    kind: &'static str,
    line: usize,
    signature: [u8; 32],
}
impl Declaration {
    fn key(&self) -> (&'static str, String, [u8; 32]) {
        (
            self.kind,
            self.symbol.rsplit_once('.').map_or("", |v| v.0).to_owned(),
            self.signature,
        )
    }
}
fn declaration(n: Node<'_>, s: &str, lang: &str) -> Option<Declaration> {
    let id = field(n, "name")?;
    if lang == "rust" && rust_test(n, s) {
        return None;
    }
    if lang == "java"
        && n.kind() == "method_declaration"
        && children(n)
            .iter()
            .filter(|c| c.kind() == "modifiers")
            .flat_map(|c| children(*c))
            .any(|x| {
                matches!(x.kind(), "annotation" | "marker_annotation")
                    && matches!(
                        value(x, "name", s).rsplit('.').next(),
                        Some("Test" | "RepeatedTest" | "ParameterizedTest")
                    )
            })
    {
        return None;
    }
    let mut parts = vec![text(id, s)];
    if lang == "go" && n.kind() == "method_declaration" {
        let m = re!(r"^\((?:\w+\s+)?\*?(\w+)\)$").captures(value(n, "receiver", s))?;
        parts.push(m.get(1)?.as_str());
    }
    for owner in std::iter::successors(n.parent(), tree_sitter::Node::parent) {
        match owner.kind() {
            "impl_item" | "mod_item" if lang == "rust" && rust_test(owner, s) => return None,
            "class_definition" | "class_declaration" | "impl_item" | "mod_item" => {
                let name = text(field(owner, "name").or_else(|| field(owner, "type"))?, s);
                if matches!(name, "tests" | "test") {
                    return None;
                }
                parts.push(name);
            }
            "function_definition"
            | "function_item"
            | "method_declaration"
            | "constructor_declaration"
            | "function_declaration"
            | "method_definition"
            | "arrow_function"
            | "function_expression" => return None,
            _ => (),
        }
    }
    parts.reverse();
    let mut hash = Sha256::new();
    hash.update(&s.as_bytes()[n.start_byte()..id.start_byte()]);
    hash.update([0]);
    hash.update(&s.as_bytes()[id.end_byte()..n.end_byte()]);
    Some(Declaration {
        symbol: parts.join("."),
        kind: n.kind(),
        line: row(id),
        signature: hash.finalize().into(),
    })
}
fn declarations(root: Node<'_>, s: &str, lang: &str) -> Vec<Declaration> {
    nodes(root)
        .into_iter()
        .filter(|n| declared(*n, lang))
        .filter_map(|n| declaration(n, s, lang))
        .collect()
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let Some(base) = repo.scope["base"].as_str() else {
        return;
    };
    let Some(paths) = repo.scope["paths"].as_array() else {
        return;
    };
    let mut tokens = BTreeMap::<_, Vec<_>>::new();
    for (p, s) in docs(repo) {
        let previous = if changed(repo, p) {
            let Some(old) = before(repo, p) else { continue };
            Some(
                references(&old)
                    .into_iter()
                    .map(|(_, _, token)| token.to_owned())
                    .collect::<HashSet<_>>(),
            )
        } else {
            None
        };
        for (symbol, line, token) in references(s) {
            if previous.as_ref().is_none_or(|items| items.contains(token)) {
                tokens
                    .entry(symbol.rsplit('.').next().unwrap().to_owned())
                    .or_default()
                    .push((p, line, symbol, token));
            }
        }
    }
    let word = re!(r"\b[A-Za-z_]\w*\b");
    for (p, s) in &repo.files {
        if tokens.is_empty() {
            return;
        }
        if discovery::language(p).is_some() {
            for m in word.find_iter(s) {
                tokens.remove(m.as_str());
            }
        }
    }
    let mut originals = BTreeMap::<_, Vec<_>>::new();
    let mut candidates = BTreeMap::<_, Vec<_>>::new();
    for dest in paths.iter().filter_map(Value::as_str).map(Path::new) {
        let p = old_path(repo, dest);
        let Some(lang) = discovery::language(p) else {
            continue;
        };
        if !eligible(p) {
            continue;
        }
        let Some(old) = before(repo, dest)
            .filter(|s| word.find_iter(s).any(|m| tokens.contains_key(m.as_str())))
        else {
            continue;
        };
        let Some(tree) = parse(p, &old).filter(|t| !t.root_node().has_error()) else {
            continue;
        };
        let mut known = HashSet::new();
        for d in declarations(tree.root_node(), &old, lang) {
            known.insert(d.symbol.clone());
            let name = d.symbol.rsplit('.').next().unwrap();
            if tokens.contains_key(name) {
                originals
                    .entry(name.to_owned())
                    .or_default()
                    .push((p, dest, d));
            }
        }
        if discovery::language(dest) == Some(lang)
            && let Some(root) = repo.tree(dest).filter(|x| !x.has_error())
        {
            for d in declarations(root, &repo.files[dest], lang) {
                if !known.contains(&d.symbol) {
                    candidates.entry((dest, d.key())).or_default().push(d);
                }
            }
        }
    }
    for (key, prior) in originals {
        let [(p, dest, d)] = prior.as_slice() else {
            continue;
        };
        let possible = candidates.get(&(*dest, d.key()));
        for (doc, line, symbol, token) in &tokens[&key] {
            if !format!(".{}", d.symbol).ends_with(&format!(".{symbol}")) {
                continue;
            }
            let mut origin = site(
                p,
                d.line,
                &format!(
                    "declaration at {}",
                    base.chars().take(12).collect::<String>()
                ),
            );
            origin["revision"] = json!(base);
            origin["path_at_head"] = json!(dest);
            let mut refs = vec![site(doc, *line, "documentation"), origin];
            let mut message = format!(
                "{symbol} was declared in the base revision. No indexed source still mentions {key}."
            );
            let mut replacement = None;
            if let Some([next]) = possible.map(Vec::as_slice) {
                message += &format!(
                    " {} has the same declaration apart from its name. Verify the rename.",
                    next.symbol
                );
                refs.push(site(dest, next.line, "possible replacement"));
                if token.matches(&key).count() == 1 {
                    replacement =
                        Some(token.replace(&key, next.symbol.rsplit('.').next().unwrap()));
                }
            }
            let rule = "doc-symbol-removed";
            a.count(rule);
            a.finding(
                rule,
                symbol,
                message,
                refs,
                "review",
                None,
                replacement.as_deref().map(|x| (*token, x)),
            );
        }
    }
}
#[test]
fn compare_signatures() {
    let signature = |s: &str| {
        let t = parse(Path::new("f.rs"), s).unwrap();
        declarations(t.root_node(), s, "rust")[0].signature
    };
    assert_eq!(signature("fn old() {}"), signature("fn new() {}"));
    assert_ne!(signature("fn old() {}"), signature("fn new(x:i32) {}"));
}
