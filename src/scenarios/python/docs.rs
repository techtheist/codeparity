//! Check structured Google, NumPy and Sphinx fields against the local
//! signature and body. Never attribute nested returns to an outer function.
use super::super::syntax::doc_params::declarations;
use super::*;
const EXCEPTIONS: [&str; 11] = [
    "ValueError",
    "TypeError",
    "RuntimeError",
    "IndexError",
    "KeyError",
    "ZeroDivisionError",
    "FileNotFoundError",
    "NotImplementedError",
    "AssertionError",
    "AttributeError",
    "TimeoutError",
];
fn simple(s: &str) -> bool {
    matches!(
        s,
        "int" | "float" | "bool" | "str" | "bytes" | "list" | "tuple" | "dict" | "set" | "None"
    )
}
fn historical(s: &str) -> bool {
    re!(r"(?i)\b(?:deprecated|removed|formerly|obsolete|no longer supported|renamed|previously|superseded|old name|historically)\b").is_match(s)
}
#[derive(Default)]
struct Fields<'a> {
    headers: Map<String, usize>,
    claims: Map<&'a str, Vec<(&'a str, usize)>>,
}
impl<'a> Fields<'a> {
    fn get(&self, key: &str) -> &[(&'a str, usize)] {
        self.claims.get(key).map(Vec::as_slice).unwrap_or_default()
    }
    fn parse(lines: &[&'a str], base: usize) -> Self {
        let mut data = Self::default();
        let mut section = "";
        let mut indent = None;
        let mut coverage = true;
        for (i, &raw) in lines.iter().enumerate() {
            let line = base + i;
            let text = raw.trim().trim_matches(['\'', '"']).trim();
            if re!(r"^(?:Notes?|Examples?|See Also)\s*:?$").is_match(text) {
                coverage = false;
            }
            let next = lines
                .get(i + 1)
                .is_some_and(|s| re!(r"^-{3,}$").is_match(s.trim()));
            if coverage {
                if let Some(c) =
                    re!(r"^(Args|Arguments|Parameters|Returns?|Yields?|Raises?):?$").captures(text)
                    && (text.ends_with(':') || next)
                {
                    data.headers
                        .entry(c[1].trim_end_matches('s').to_lowercase())
                        .or_insert(line);
                }
                if let Some(c) =
                    re!(r"^:(returns?|rtype|yields?|ytype|raises?|param|type)\b").captures(text)
                {
                    data.headers
                        .entry(
                            match c[1].trim_end_matches('s') {
                                "rtype" => "return",
                                "ytype" => "yield",
                                s => s,
                            }
                            .into(),
                        )
                        .or_insert(line);
                }
            }
            let text = if i == 0 {
                raw.trim()
                    .trim_start_matches(['r', 'u', 'R', 'U'])
                    .trim_start_matches(['\'', '"'])
                    .trim_end_matches(['\'', '"'])
            } else {
                text
            };
            if text.is_empty() || text.len() > 350 || historical(text) {
                continue;
            }
            if re!(r"^(Args|Arguments|Parameters|Returns?|Yields?|Raises?|Examples?|Notes?|See Also):?$").is_match(text) {
                section = text.trim_end_matches(':');
                indent = None;
                continue;
            }
            if re!(r"^-{3,}$").is_match(text)
                || matches!(
                    section,
                    "Example" | "Examples" | "Note" | "Notes" | "See Also"
                )
            {
                continue;
            }
            let mut record = |k: &'a str, v: &'a str| {
                if k == ":raises" || simple(v) {
                    data.claims.entry(k).or_default().push((v, line));
                }
            };
            if let Some(c) = re!(r"^:(?:type\s+(\w+)\s*:\s*(\w+)$|param\s+(\w+)\s+(\w+):|rtype:\s*(\w+)$|raises?\s+([\w.]+):)").captures(text) {
                let group = |i| c.get(i).map(|m| m.as_str()).unwrap_or("");
                if c.get(6).is_some() {
                    record(":raises", group(6));
                } else if c.get(5).is_some() {
                    record("return", group(5));
                } else if c.get(4).is_some() {
                    record(group(4), group(3));
                } else {
                    record(group(1), group(2));
                }
                continue;
            }
            if section.is_empty() {
                continue;
            }
            let depth = raw.len() - raw.trim_start().len();
            if depth != *indent.get_or_insert(depth) {
                continue;
            }
            if section.starts_with("Raise") {
                if let Some(c) = re!(r"^([\w.]+)(?:\s*:|$)").captures(text) {
                    let e = c.get(1).unwrap().as_str();
                    record(":raises", if e.ends_with("Error") { e } else { "unknown" });
                }
            } else if section.starts_with("Return") || section.starts_with("Yield") {
                if let Some(c) = re!(r"^(\w+)(?:\s*:|$)").captures(text) {
                    record(
                        if section.starts_with("Yield") {
                            "yield"
                        } else {
                            "return"
                        },
                        c.get(1).unwrap().as_str(),
                    );
                }
                section = "";
            } else if let Some(c) =
                re!(r"^([a-zA-Z_]\w*)\s*(?:\((\w+)\)\s*:|\s:\s+(\w+)$)").captures(text)
            {
                record(
                    c.get(1).unwrap().as_str(),
                    c.get(2).or_else(|| c.get(3)).unwrap().as_str(),
                );
            }
        }
        data
    }
}
fn exception(n: N<'_>) -> Option<&str> {
    let expr = n.at(0);
    let name = if expr.is("call") {
        expr.func().id()
    } else {
        expr.id()
    };
    (n.is("raise_statement") && EXCEPTIONS.contains(&name)).then_some(name)
}
/// Check declared types, missing fields and explicit exceptions in this lexical scope.
fn contract(m: &Module, f: N, a: &mut Audit) {
    let doc = f.doc();
    if !doc.some()
        || doc.end() - doc.line() > 250
        || !re!(r#"^\s*[ruRU]?(?:"{3}|'{3})"#).is_match(m.lines[doc.line() - 1])
    {
        return;
    }
    let lines = &m.lines[doc.line() - 1..doc.end()];
    let fields = Fields::parse(lines, doc.line());
    let name = f.name();
    let path = m.path;
    let params = f.params();
    let returns = f.field("return_type");
    let stmts = f.statements();
    let body = stmts.iter().flat_map(|n| n.scope()).collect::<Vec<_>>();
    let generator = body.iter().find(|n| n.is("yield"));
    let handler = body
        .iter()
        .any(|n| matches!(n.kind(), "try_statement" | "with_statement"));
    let errors = body
        .iter()
        .filter_map(|&n| exception(n).map(|e| (n.line(), e)))
        .collect::<Vec<_>>();
    let headers = &fields.headers;
    if let Some(&first) = headers.values().min()
        && !handler
        && !name.starts_with('_')
        && !f
            .field("parameters")
            .children()
            .any(|p| p.text().starts_with('*') && !p.is("keyword_separator"))
        && stmts.iter().any(|n| {
            !matches!(
                n.kind(),
                "pass_statement"
                    | "ellipsis"
                    | "string"
                    | "integer"
                    | "float"
                    | "true"
                    | "false"
                    | "none"
            )
        })
    {
        let mut report = |rule: &str, key: &str, row, target, reason: &str| {
            a.count(rule);
            a.finding(
                rule,
                format!("{name}/{key}"),
                format!("{name} {reason}"),
                vec![
                    site(path, row, "docstring"),
                    site(path, target, "implementation"),
                ],
                "review",
                None,
                None,
            );
        };
        let documented = declarations(doc.text())
            .into_iter()
            .map(|(_, k, _, _)| k)
            .collect::<Set<_>>();
        if !documented.is_empty()
            && documented
                .iter()
                .all(|key| params.iter().any(|p| p.name == key))
            && !historical(doc.text())
            && !re!(r"(?m)^\s*\w+\s*,\s*\w+\s*:").is_match(doc.text())
        {
            for p in &params {
                let k = p.name;
                if !documented.contains(k) && !matches!(k, "self" | "cls") && !k.starts_with('_') {
                    report(
                        "python-doc-param-missing",
                        k,
                        first,
                        p.line,
                        &format!("accepts {k}, which is absent from its documented parameters."),
                    );
                }
            }
        }
        if let Some(y) = generator {
            if !headers.contains_key("yield") && !headers.contains_key("return") {
                report("python-doc-yield-missing", "yield", first, y.line(), "yields values without a Yields section.");
            } else if let [(stated, row)] = fields.get("yield")
                && let Some(c) = re!(r"^(?:Iterator|Generator|AsyncIterator|AsyncGenerator|Iterable)\s*\[\s*(\w+)\s*[,\]]").captures(returns.text())
                && simple(&c[1])
                && c[1] != **stated
            {
                let line = returns.line() + returns.text()[..c.get(1).unwrap().start()].matches('\n').count();
                report("python-doc-yield-type", "yield", *row, line, &format!("documents yielded {stated} values but annotates {} elements.", &c[1]));
            }
        } else {
            if let Some(&line) = headers.get("yield") {
                report(
                    "python-doc-yield-extra",
                    "yield",
                    line,
                    f.line(),
                    "has a Yields section but no yield in its own body.",
                );
            }
            let ret = body
                .iter()
                .find(|n| n.is("return_statement") && n.at(0).some() && !n.at(0).is("none"));
            if let Some(r) = ret
                && simple(returns.text())
                && returns.text() != "None"
                && !headers.contains_key("return")
            {
                report(
                    "python-doc-return-missing",
                    "return",
                    first,
                    r.line(),
                    "returns an annotated value without a return field.",
                );
            }
            if ret.is_none()
                && let Some(&line) = headers.get("return")
                && !returns.some()
                && let [(value, _)] = fields.get("return")
                && *value != "None"
                && !body.iter().any(|n| n.is("raise_statement"))
            {
                report(
                    "python-doc-return-extra",
                    "return",
                    line,
                    f.line(),
                    "documents a result but has no value-returning statement.",
                );
            }
        }
        if !headers.contains_key("raise") && !re!(r"(?i)\braises?\b").is_match(doc.text()) {
            for &(line, e) in &errors {
                if e != "NotImplementedError" {
                    report(
                        "python-doc-raises-missing",
                        e,
                        first,
                        line,
                        &format!("explicitly raises {e} but has no exception section."),
                    );
                }
            }
        }
    }
    for (key, ty) in params
        .iter()
        .map(|p| (p.name, p.ty))
        .chain([("return", returns)])
    {
        let [(stated, row)] = fields.get(key) else {
            continue;
        };
        let actual = ty.text();
        if !simple(actual) || key == "return" && generator.is_some() {
            continue;
        }
        let rule = if key == "return" {
            "python-doc-return-type"
        } else {
            "python-doc-param-type"
        };
        let subject = format!("{name}/{key}");
        let refs = vec![
            site(path, *row, "documentation"),
            site(path, ty.line(), "type annotation"),
        ];
        a.count(rule);
        if *stated == actual {
            a.links
                .push(json!({"rule":rule,"subject":subject,"evidence":refs}));
        } else {
            a.finding(rule, subject, format!("{name} documents {key} as {stated}. The annotation says {actual}. Check the intended public type."), refs, "review", None, Some((stated, actual)));
        }
    }
    let raises = fields.get(":raises");
    if handler || raises.is_empty() || raises.iter().any(|(e, _)| !EXCEPTIONS.contains(e)) {
        return;
    }
    for (line, e) in errors {
        let mut refs = raises
            .iter()
            .map(|(_, row)| site(path, *row, "documented exception"))
            .collect::<Vec<_>>();
        refs.push(site(path, line, "explicit raise"));
        let ok = raises
            .iter()
            .any(|(name, _)| *name == e || (*name, e) == ("RuntimeError", "NotImplementedError"));
        compare(
            a,
            "python-doc-raises",
            &format!("{name}/{e}"),
            ok,
            format!(
                "{name} explicitly raises {e}. Its documented exception list omits that name. Check reachability and public handling."
            ),
            refs,
            None,
        );
    }
}

/// Check single-line doctest calls for unknown keywords and omitted or repeated arguments.
fn examples(m: &Module, f: N, a: &mut Audit) {
    let doc = f.doc();
    if !doc.some()
        || f.decorated()
        || f.field("parameters")
            .children()
            .any(|p| p.text().starts_with("**"))
    {
        return;
    }
    let params = f.params();
    let allowed = params
        .iter()
        .filter(|p| !p.pos_only)
        .map(|p| p.name)
        .collect::<Set<_>>();
    let name = f.name();
    for i in doc.line()..=doc.end() {
        let line = m.lines[i - 1].trim();
        let Some(src) = line.strip_prefix(">>> ") else {
            continue;
        };
        if line.len() > 512
            || line.contains("# doctest:")
            || i < doc.end()
                && ["Traceback (", "..."]
                    .iter()
                    .any(|s| m.lines[i].trim_start().starts_with(s))
        {
            continue;
        }
        expression(src, |call| {
            if call.func().id() != name || call.keywords().any(|k| k.name().is_empty()) {
                return None;
            }
            let refs = vec![
                site(m.path, i, "example call"),
                site(m.path, f.line(), "function signature"),
            ];
            let mut unknown = false;
            for k in call.keywords() {
                let key = k.name();
                let ok = allowed.contains(key);
                unknown |= !ok;
                let keys = allowed
                    .iter()
                    .map(|v| quote(v))
                    .collect::<Vec<_>>()
                    .join(", ");
                compare(
                    a,
                    "doc-example-keyword",
                    &format!("{name}/{key}"),
                    ok,
                    format!(
                        "Example passes {key} to {name}. Declared keyword parameters are [{keys}]."
                    ),
                    refs.clone(),
                    None,
                );
            }
            if unknown || call.args().iter().any(|n| n.is("list_splat")) {
                return None;
            }
            let count = call.args().len();
            let mut supplied = params
                .iter()
                .filter(|p| !p.kw_only)
                .take(count)
                .map(|p| p.name)
                .collect::<Set<_>>();
            let problem = if count > supplied.len()
                && !f
                    .field("parameters")
                    .walk()
                    .any(|p| p.is("list_splat_pattern"))
            {
                Some(format!(
                    "supplies {count} positional arguments but accepts at most {}",
                    supplied.len()
                ))
            } else if let Some(k) = call.keywords().find(|k| !supplied.insert(k.name())) {
                Some(format!("supplies {} twice", k.name()))
            } else {
                let missing = params
                    .iter()
                    .filter(|p| !p.default.some() && !supplied.contains(p.name))
                    .map(|p| p.name)
                    .collect::<Vec<_>>();
                (!missing.is_empty())
                    .then(|| format!("omits {} from the required arguments", missing.join(", ")))
            };
            let rule = "doc-example-arguments";
            a.count(rule);
            if let Some(reason) = problem {
                let scope = format!("({}, {})", quote(&m.path.to_string_lossy()), quote(&reason));
                a.finding(
                    rule,
                    name,
                    format!("The documented call to {name} {reason}."),
                    refs,
                    "review",
                    Some(Path::new(&scope)),
                    None,
                );
            } else {
                a.links
                    .push(json!({"rule":rule,"subject":name,"evidence":refs}));
            }
            Some(())
        });
    }
}
pub(super) fn check(m: &Module, a: &mut Audit) {
    if [
        "Args:",
        "Arguments:",
        "Parameters",
        "Return",
        "Yield",
        "Raise",
        ":type ",
        ":rtype:",
        ":param ",
        ":raise",
        ":return",
        ":yield",
    ]
    .iter()
    .any(|s| m.source.contains(s))
    {
        for f in m
            .tree
            .walk()
            .filter(|n| n.is("function_definition") && !n.decorated())
        {
            contract(m, f, a);
        }
    }
    if m.source.contains(">>> ") {
        for f in m.tree.children().filter(|n| n.is("function_definition")) {
            examples(m, f, a);
        }
    }
}
#[test]
fn structured_claims() {
    let fields = Fields::parse(
        &["Args:", "  count (int): Number", "Returns:", "  str: Label"],
        2,
    );
    assert_eq!(fields.get("count"), [("int", 3)]);
    assert_eq!(fields.get("return"), [("str", 5)]);
}
