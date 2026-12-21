//! Match a literal TOML test fixture and successful loader assertion to a
//! direct overlay validation call. Leave unasserted and dynamic inputs out.
use super::*;
struct Fixture<'a> {
    test: &'a Path,
    loader: &'a str,
    call: usize,
    assertion: usize,
    key: String,
    line: usize,
}
/// Follow literal TOML writes through loader results to successful assertions.
fn inputs<'a>(m: &Module<'a>, f: N<'a>, out: &mut Vec<Fixture<'a>>) {
    let imports = m
        .tree
        .children()
        .filter(|n| n.is("import_from_statement"))
        .flat_map(bindings::aliases)
        .filter(|(sym, key)| sym == key)
        .map(|(s, _)| s)
        .collect::<Set<_>>();
    for block in std::iter::once(f).chain(f.body().scope().filter(|n| n.is("with_statement"))) {
        let mut files: Map<&str, Vec<(String, usize)>> = Map::new();
        let mut results = Map::new();
        for stmt in block.body().children() {
            if stmt.is("assignment") {
                let dest = stmt.field("left").id();
                if dest.is_empty() {
                    continue;
                }
                files.remove(dest);
                results.remove(dest);
                let call = stmt.field("right");
                let args = call.args();
                if let [.., file, body] = args.as_slice()
                    && call.func().id().contains("write")
                    && file.string().is_some_and(|f| f.ends_with(".toml"))
                    && let Some(content) = body.string()
                    && let Ok(table) = toml::from_str::<toml::Table>(&content)
                {
                    files.insert(
                        dest,
                        table.keys().map(|k| (k.clone(), body.line())).collect(),
                    );
                }
                if let Some(arg) = args.first()
                    && matches!(arg.kind(), "list" | "tuple")
                {
                    let keys = arg
                        .children()
                        .filter_map(|k| files.get(k.id()))
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>();
                    if !keys.is_empty() {
                        results.insert(dest, (call.func().id(), call.line(), keys));
                    }
                } else if let [arg] = args.as_slice()
                    && let Some(value) = results
                        .get(if arg.is("attribute") {
                            arg.field("object").id()
                        } else {
                            arg.id()
                        })
                        .cloned()
                {
                    results.insert(dest, value);
                }
            } else if stmt.is("assert_statement")
                || stmt.method().starts_with("assert") && !stmt.method().contains("Raises")
            {
                for name in stmt.walk().filter(|n| n.is("identifier")) {
                    if let Some((loader, call, keys)) = results.remove(name.id())
                        && imports.contains(loader)
                    {
                        out.extend(keys.into_iter().map(|(key, line)| Fixture {
                            test: m.path,
                            loader,
                            call,
                            assertion: stmt.line(),
                            key,
                            line,
                        }));
                    }
                }
            }
        }
    }
}
struct Guard<'a> {
    name: &'a str,
    keys: &'a str,
    allowed: Vec<String>,
    decl: usize,
    diff: usize,
    raise: usize,
}
/// Locate direct rejection after subtracting an explicit allowlist.
fn guards<'a>(m: &Module<'a>) -> Vec<Guard<'a>> {
    let mut result = vec![];
    let constants = cli::constants(m);
    for f in m.functions() {
        let Some(param) = f.params().into_iter().find(|p| !p.kw_only && !p.pos_only) else {
            continue;
        };
        for pair in f.body().children().collect::<Vec<_>>().windows(2) {
            let (assign, guard) = (pair[0], pair[1]);
            let name = assign.field("left").id();
            if !assign.is("assignment")
                || !guard.is("if_statement")
                || name.is_empty()
                || guard.field("condition").id() != name
            {
                continue;
            }
            let mut expr = assign.field("right");
            if expr.func().id() == "sorted" {
                expr = expr.arguments().at(0);
            }
            let left = expr.field("left");
            let keys = expr.field("right").id();
            if !expr.is("binary_operator")
                || expr.op(0) != "-"
                || left.func().id() != "set"
                || left.args().len() != 1
                || left.args()[0].id() != param.name
            {
                continue;
            }
            let Some((decl, cli::Literal::Items(allowed))) = constants.get(keys) else {
                continue;
            };
            for raise in guard
                .field("consequence")
                .children()
                .filter(|s| s.is("raise_statement"))
            {
                result.push(Guard {
                    name: f.name(),
                    keys,
                    allowed: allowed.clone(),
                    decl: *decl,
                    diff: assign.line(),
                    raise: raise.line(),
                });
            }
        }
    }
    result
}
pub(super) fn check(repo: &Repo, modules: &Map<&Path, Module>, a: &mut Audit) {
    let mut fixtures = vec![];
    for m in modules
        .values()
        .filter(|m| m.test && m.source.contains(".toml"))
    {
        for f in m
            .tree
            .walk()
            .filter(|f| f.sync() && f.name().starts_with("test"))
        {
            inputs(m, f, &mut fixtures);
        }
    }
    if fixtures.is_empty() {
        return;
    }
    for m in modules
        .values()
        .filter(|m| !m.test && m.source.to_ascii_lowercase().contains("overlay"))
    {
        for guard in guards(m) {
            for loader in m.functions() {
                for stmt in loader
                    .walk()
                    .filter(|n| {
                        n.is("if_statement")
                            && n.field("condition")
                                .id()
                                .to_ascii_lowercase()
                                .contains("overlay")
                    })
                    .flat_map(|n| n.field("consequence").children())
                    .filter(|n| n.func().id() == guard.name)
                {
                    for case in fixtures.iter().filter(|t| t.loader == loader.name()) {
                        a.count("overlay-guard");
                        if guard.allowed.contains(&case.key) {
                            continue;
                        }
                        let path = m.path;
                        let mut refs = vec![
                            site(path, stmt.line(), "overlay guard"),
                            site(path, guard.decl, "allowed keys"),
                            site(path, guard.diff, "set difference"),
                            site(path, guard.raise, "raise"),
                            site(case.test, case.line, "TOML input"),
                            site(case.test, case.call, "loader call"),
                            site(case.test, case.assertion, "success assertion"),
                        ];
                        for (doc, text) in repo
                            .files
                            .iter()
                            .filter(|(p, _)| p.extension().is_some_and(|e| e == "md"))
                        {
                            let mut overlay = false;
                            for (i, s) in text.lines().enumerate() {
                                if s.starts_with("## ") {
                                    overlay = s.to_lowercase().contains("overlay");
                                }
                                if overlay && s.trim() == format!("- \x60{}\x60", case.key) {
                                    refs.push(site(doc, i + 1, "overlay documentation"));
                                }
                            }
                        }
                        a.finding(
                            "overlay-guard",
                            format!("{}/{}", case.loader, case.key),
                            format!("Tests expect {} to return for an overlay containing {}. The overlay guard raises for keys outside {}, which excludes {}.", case.loader, case.key, guard.keys, case.key),
                            refs,
                            "review",
                            Some(path),
                            None,
                        );
                    }
                }
            }
        }
    }
}
#[test]
fn non_rejecting_guard_is_ignored() {
    let s = "KEYS={'a'}\ndef reject(x):\n    unknown=set(x)-KEYS\n    if unknown: return";
    let tree = parse(Path::new("cfg.py"), s).unwrap();
    assert!(guards(&Module::new(Path::new("cfg.py"), s, tree.root_node())).is_empty());
}
