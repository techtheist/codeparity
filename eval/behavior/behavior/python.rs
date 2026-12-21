//! Index Python functions, imported result assertions and short raising helpers from syntax only.
use super::*;
use index::{N, sentences, stem};
fn walk<'a>(statements: &[N<'a>]) -> Vec<N<'a>> {
    let mut pending = statements.iter().copied().rev().collect::<Vec<_>>();
    let mut out = vec![];
    while let Some(n) = pending.pop() {
        if matches!(
            n.kind(),
            "function_definition" | "class_definition" | "lambda" | "comment"
        ) {
            continue;
        }
        out.push(n);
        pending.extend(n.children().into_iter().rev());
    }
    out
}

fn literal(n: N<'_>) -> Option<&str> {
    if n.kind() != "string" {
        return None;
    }
    let s = n.s().trim_start_matches(['r', 'R', 'u', 'U']);
    for q in ["'''", "\"\"\"", "'", "\""] {
        if let Some(v) = s.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return Some(v);
        }
    }
    None
}

fn call_name(n: N<'_>) -> &str {
    match n.field("function") {
        Some(f) if f.kind() == "identifier" => f.s(),
        Some(f) if f.kind() == "attribute" => f.val("attribute"),
        _ => "",
    }
}

fn helpers(module: N, lines: &[&str]) -> BTreeMap<String, Vec<Value>> {
    let mut constants = HashMap::new();
    for stmt in module.children() {
        let Some(assign) = stmt
            .first()
            .filter(|n| n.kind() == "assignment" && n.end() - n.line() < 20)
        else {
            continue;
        };
        let Some(mut value) = assign.field("right") else {
            continue;
        };
        if matches!(call_name(value), "set" | "frozenset")
            && let Some(arg) = value.field("arguments").and_then(N::first)
        {
            value = arg;
        }
        if matches!(value.kind(), "list" | "set" | "tuple") {
            constants.insert(assign.val("left"), (assign.line(), assign.end()));
        }
    }
    let mut out = BTreeMap::new();
    for f in module
        .children()
        .into_iter()
        .map(|n| n.field("definition").unwrap_or(n))
        .filter(|f| f.kind() == "function_definition" && f.end() - f.line() <= 35)
    {
        let nodes = walk(&f.field("body").into_iter().collect::<Vec<_>>());
        if !nodes.iter().any(|n| n.kind() == "raise_statement") {
            continue;
        }
        let mut ranges = nodes
            .iter()
            .filter(|n| n.kind() == "identifier")
            .filter_map(|n| constants.get(n.s()).copied())
            .collect::<BTreeSet<_>>();
        ranges.insert((f.line(), f.end()));
        out.insert(
            f.val("name").to_owned(),
            ranges
                .into_iter()
                .map(|(a, b)| json!({"lines":[a,b],"text":lines[a-1..b].join("\n")}))
                .collect(),
        );
    }
    out
}

pub(super) fn index(out: &mut Inventory, file: &str, root: N, modules: &HashSet<&str>) {
    let test = Path::new(file).iter().any(|s| s == "tests" || s == "test")
        || stem(file).starts_with("test_")
        || stem(file).ends_with("_test");
    let lines = root.1.split('\n').collect::<Vec<_>>();
    let comments = root
        .all()
        .filter(|n| n.kind() == "comment")
        .map(|n| (n.line(), n))
        .collect::<HashMap<_, _>>();
    let mut imported = HashMap::new();
    let mut aliases = HashSet::new();
    for stmt in root
        .children()
        .into_iter()
        .filter(|n| matches!(n.kind(), "import_statement" | "import_from_statement"))
    {
        for item in stmt.0.children_by_field_name("name", &mut stmt.0.walk()) {
            let item = N(item, root.1);
            let (name, alias) = if item.kind() == "aliased_import" {
                (item.val("name"), item.val("alias"))
            } else {
                (item.s(), item.s())
            };
            if stmt.kind() == "import_from_statement" {
                imported.insert(alias, name);
            } else if modules.contains(name.rsplit('.').next().unwrap()) {
                aliases.insert(alias);
            }
        }
    }
    if test {
        for n in root
            .all()
            .filter(|n| n.kind() == "attribute" && aliases.contains(n.val("object")))
        {
            imported.insert(n.s(), n.val("attribute"));
        }
    }
    let helpers = if test {
        BTreeMap::new()
    } else {
        helpers(root, &lines)
    };
    let mut pending = root
        .children()
        .into_iter()
        .rev()
        .map(|n| (n, ""))
        .collect::<Vec<_>>();
    while let Some((stmt, owner)) = pending.pop() {
        let f = stmt.field("definition").unwrap_or(stmt);
        let name = f.val("name");
        if f.kind() == "class_definition"
            && let Some(body) = f.field("body")
        {
            pending.extend(body.children().into_iter().rev().map(|n| (n, name)));
            continue;
        }
        if f.kind() != "function_definition" || (test && !name.starts_with("test")) {
            continue;
        }
        let Some(body) = f.field("body") else {
            continue;
        };
        let mut statements = body
            .children()
            .into_iter()
            .filter(|n| n.kind() != "comment")
            .collect::<Vec<_>>();
        let mut docs = vec![];
        if let Some(first) = statements
            .first()
            .copied()
            .filter(|n| n.kind() == "expression_statement")
            && let Some(doc) = first.first().and_then(literal)
        {
            if !test {
                docs.push(json!({"line":first.line(),"text":doc}));
                out.docs.extend(sentences(
                    file,
                    doc,
                    first.line() - 1,
                    false,
                    Some(f.line()),
                ));
            }
            statements.remove(0);
        }
        let Some(first) = statements.first().map(|x| x.line()) else {
            continue;
        };
        let end = statements.last().unwrap().end();
        let nodes = walk(&statements);
        let calls = nodes
            .iter()
            .filter(|n| n.kind() == "call")
            .map(|n| call_name(*n))
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let mut notes = vec![];
        let mut clean = vec![];
        for i in f.line()..=end {
            let mut line = lines[i - 1];
            if let Some(tok) = comments.get(&i) {
                notes.push(json!({"line":i,"text":tok.s()}));
                line = &line[..tok.0.start_position().column];
            }
            if i >= first {
                clean.push(line);
            }
        }
        for i in (f.line().saturating_sub(4).max(1)..f.line()).rev() {
            let Some(tok) = comments.get(&i).filter(|n| n.s() == lines[i - 1].trim()) else {
                break;
            };
            notes.push(json!({"line":i,"text":tok.s()}));
        }
        let raw = lines[first - 1..end].join("\n");
        let clean = clean.join("\n");
        let content = statements
            .iter()
            .map(|n| n.s())
            .collect::<Vec<_>>()
            .join(" ");
        let desc = format!(
            "{} {} {} {}",
            rank::plain(name),
            rank::plain(owner),
            rank::plain(stem(file)),
            rank::plain(&content)
                .split_whitespace()
                .take(120)
                .collect::<Vec<_>>()
                .join(" ")
        );
        let mut method = Method {
            file: file.to_owned(),
            name: name.to_owned(),
            line: f.line(),
            first,
            body: raw,
            clean,
            desc,
            comments: notes,
            docs,
            helpers: calls
                .iter()
                .filter_map(|c| helpers.get(c).map(|v| (c.clone(), v.clone())))
                .collect(),
            syntax_calls: calls.clone(),
            calls,
            ..Default::default()
        };
        for node in nodes {
            if node.kind() == "return_statement" {
                method.returns.push(json!({"line":node.line(),"guards":[]}));
            }
            if let Some(v) = literal(node)
                && (15..=240).contains(&v.chars().count())
                && v.split_whitespace().count() >= 3
            {
                method.literals.insert(v.to_owned(), node.line());
                if node.parent().is_some_and(|p| {
                    p.kind() == "argument_list"
                        && p.parent()
                            .is_some_and(|x| call_name(x).starts_with("assert"))
                }) {
                    method.asserted.insert(v.to_owned(), node.line());
                }
            }
        }
        if test {
            assertions(&statements, &imported, &mut method);
        }
        out.push(method, test);
    }
}

fn assertions(statements: &[N], imports: &HashMap<&str, &str>, method: &mut Method) {
    let mut origins = HashMap::new();
    for stmt in statements {
        let expr = if stmt.kind() == "expression_statement" {
            stmt.first().unwrap_or(*stmt)
        } else {
            *stmt
        };
        match expr.kind() {
            "assignment" => {
                let Some(value) = expr.field("right") else {
                    continue;
                };
                let mut sources = walk(&[value])
                    .into_iter()
                    .filter(|n| n.kind() == "identifier")
                    .filter_map(|n| origins.get(n.s()).copied())
                    .collect::<BTreeSet<_>>();
                if value.kind() == "call"
                    && let Some(name) = imports.get(value.val("function"))
                {
                    sources.clear();
                    sources.insert(*name);
                }
                let dest = expr.val("left");
                origins.remove(dest);
                if sources.len() == 1 {
                    origins.insert(dest, sources.pop_first().unwrap());
                }
            }
            "assert_statement" | "call" => {
                let args = if expr.kind() == "assert_statement" {
                    expr.first().into_iter().collect::<Vec<_>>()
                } else {
                    let name = call_name(expr);
                    if !name.starts_with("assert") {
                        continue;
                    }
                    let count = if matches!(
                        name,
                        "assertEqual"
                            | "assertNotEqual"
                            | "assertIn"
                            | "assertNotIn"
                            | "assertIs"
                            | "assertIsNot"
                    ) {
                        2
                    } else {
                        1
                    };
                    expr.field("arguments")
                        .into_iter()
                        .flat_map(N::children)
                        .take(count)
                        .collect()
                };
                for node in walk(&args) {
                    if node.kind() == "identifier"
                        && let Some(name) = origins.get(node.s())
                    {
                        method
                            .checks
                            .entry((*name).to_owned())
                            .or_default()
                            .insert(stmt.line());
                    }
                }
            }
            "with_statement" => {
                if let Some(body) = stmt.field("body") {
                    assertions(&body.children(), imports, method);
                }
                origins.clear();
            }
            _ if stmt.kind() != "expression_statement" && stmt.kind() != "comment" => {
                origins.clear();
            }
            _ => (),
        }
    }
}

#[test]
fn overwritten_value_is_not_evidence() {
    let file = "test_job.py";
    let source =
        "from app import run\ndef test_run():\n    x = run()\n    x = 42\n    assert x == 42\n";
    let tree = scenarios::parse(Path::new(file), source).unwrap();
    let mut inv = Inventory::default();
    index(&mut inv, file, N(tree.root_node(), source), &HashSet::new());
    assert_eq!(inv.tests.len(), 1);
    assert!(inv.tests[0].checks.is_empty());
}
