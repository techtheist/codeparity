//! Trace bounded literal witnesses through branch conditions, returns, raises
//! and at most three local helper calls. Never run or import the target.
use super::*;
use Scalar::*;
type Args<'a> = Map<&'a str, Scalar>;
pub(super) fn cmp<T: Ord>(left: T, op: &str, right: T) -> Option<bool> {
    Some(match op {
        "==" => left == right,
        "!=" => left != right,
        "<" => left < right,
        "<=" => left <= right,
        ">" => left > right,
        ">=" => left >= right,
        _ => return None,
    })
}
/// Evaluate supported scalar expressions with Python short-circuit semantics.
pub(super) fn eval(
    n: N,
    args: &Args,
    trace: &mut Vec<usize>,
    allow_int: bool,
    depth: u8,
) -> Option<Scalar> {
    if depth > 50 {
        return None;
    }
    let resolve = |child, t: &mut Vec<usize>| eval(child, args, t, allow_int, depth + 1);
    match n.kind() {
        "identifier" => args.get(n.id()).cloned(),
        "conditional_expression" => {
            trace.push(n.at(1).line());
            let choice = if resolve(n.at(1), trace)?.truth() {
                0
            } else {
                2
            };
            resolve(n.at(choice), trace)
        }
        "not_operator" => Some(Bool(!resolve(n.at(0), trace)?.truth())),
        "boolean_operator" => {
            let x = resolve(n.at(0), trace)?;
            if x.truth() == (n.field("operator").text() == "or") {
                Some(x)
            } else {
                resolve(n.at(1), trace)
            }
        }
        "comparison_operator" => {
            let mut left = resolve(n.at(0), trace)?;
            for (i, child) in n.children().skip(1).enumerate() {
                let right = resolve(child, trace)?;
                let op = n.op(i);
                let ok = if matches!(op, "is" | "is not") && right == Null {
                    (left == Null) == (op == "is")
                } else if left.same(&right) && left != Null {
                    cmp(&left, op, &right)?
                } else {
                    return None;
                };
                if !ok {
                    return Some(Bool(false));
                }
                left = right;
            }
            Some(Bool(true))
        }
        "call" if allow_int && n.func().id() == "int" && n.arguments().children().count() == 1 => {
            match resolve(n.arguments().at(0), trace)? {
                v @ Int(_) => Some(v),
                Str(v) if re!(r"^[+-]?[0-9]{1,18}$").is_match(&v) => Some(Int(v.parse().ok()?)),
                _ => None,
            }
        }
        _ => Scalar::parse(n),
    }
}
fn bind(f: N, call: N, mut resolve: impl FnMut(N) -> Option<Scalar>) -> Option<Vec<Scalar>> {
    let params = f.params();
    let mut bound = vec![None; params.len()];
    for (i, arg) in call.args().into_iter().enumerate() {
        *bound.get_mut(i)? = Some(resolve(arg)?);
    }
    for kw in call.keywords() {
        let i = params.iter().position(|p| p.name == kw.name())?;
        if bound[i].is_some() {
            return None;
        }
        bound[i] = Some(resolve(kw.field("value"))?);
    }
    bound
        .into_iter()
        .zip(params)
        .map(|(v, p)| v.or_else(|| Scalar::parse(p.default)))
        .collect()
}
/// Follow only the selected branches and retain source lines for every decision.
pub(super) fn trace(
    f: N,
    inputs: &[Scalar],
    helpers: &Map<&str, N>,
    allow_int: bool,
    depth: u8,
) -> Option<(Scalar, Vec<usize>)> {
    if depth > 3 || f.walk().any(|n| n.is("yield")) {
        return None;
    }
    let mut steps = vec![];
    let args = f
        .params()
        .into_iter()
        .map(|p| p.name)
        .zip(inputs.iter().cloned())
        .collect::<Map<_, _>>();
    let mut pending = f.statements();
    pending.reverse();
    while let Some(stmt) = pending.pop() {
        match stmt.kind() {
            "if_statement" => {
                let mut selected = stmt;
                for branch in std::iter::once(stmt).chain(
                    stmt.children()
                        .filter(|n| matches!(n.kind(), "else_clause" | "elif_clause")),
                ) {
                    let condition = branch.field("condition");
                    if branch.is("else_clause") {
                        selected = branch.body();
                        break;
                    }
                    steps.push(condition.line());
                    if eval(condition, &args, &mut steps, allow_int, 0)?.truth() {
                        selected = branch.field("consequence");
                        break;
                    }
                }
                if selected.is("block") {
                    let start = pending.len();
                    pending.extend(selected.children());
                    pending[start..].reverse();
                }
            }
            "raise_statement" => {
                let mut exc = stmt.at(0);
                if stmt.field("cause").some() {
                    return None;
                }
                if exc.is("call") {
                    for arg in exc.arguments().children() {
                        Scalar::parse(arg)?;
                    }
                    exc = exc.func();
                }
                if !exc.id().ends_with("Error") {
                    return None;
                }
                steps.push(stmt.line());
                return Some((Error(exc.id().into()), steps));
            }
            "return_statement" => {
                let expr = stmt.at(0);
                if expr.is("call")
                    && let Some(&target) = helpers.get(expr.func().id())
                {
                    if args.contains_key(expr.func().id()) {
                        return None;
                    }
                    let values = bind(target, expr, |x| eval(x, &args, &mut steps, allow_int, 0))?;
                    let (result, nested) = trace(target, &values, helpers, allow_int, depth + 1)?;
                    steps.extend([stmt.line(), target.line()]);
                    steps.extend(nested);
                    return Some((result, steps));
                }
                let value = if expr.some() {
                    eval(expr, &args, &mut steps, allow_int, 0)?
                } else {
                    Null
                };
                let mut seen = Set::new();
                steps.retain(|&line| line != stmt.line() && seen.insert(line));
                steps.push(stmt.line());
                return Some((value, steps));
            }
            _ => return None,
        }
    }
    None
}
fn unary<T>(src: &str, op: impl FnOnce(N) -> Option<T>) -> Option<T> {
    let t = parse(Path::new("unary.py"), src)?;
    let root = N::new(t.root_node(), src);
    let f = root.at(0);
    if t.root_node().has_error()
        || root.children().count() != 1
        || !f.sync()
        || f.params().len() != 1
        || f.field("parameters").children().count() != 1
    {
        return None;
    }
    op(f)
}
/// Check a proposed model counterexample against a complete unary definition.
pub fn outcome(src: &str, arg: &Value) -> Option<Value> {
    let v = match arg {
        Value::String(s) if s.chars().count() <= 80 && !s.chars().any(char::is_control) => {
            Str(s.clone())
        }
        Value::Bool(b) => Bool(*b),
        Value::Null => Null,
        Value::Number(n) => Int(n.to_string().parse().ok()?),
        _ => return None,
    };
    unary(src, |f| {
        Some(trace(f, &[v], &Map::new(), false, 0)?.0.json())
    })
}
/// Provide bounded threshold examples for inference without executing Python.
pub fn traces(src: &str) -> Value {
    unary(src, |f| {
        let p = f.params()[0];
        if p.ty.some() && p.ty.text() != "int" {
            return None;
        }
        let mut candidates = vec![];
        for c in f
            .walk()
            .filter(|n| n.is("comparison_operator") && n.at(0).id() == p.name)
        {
            for operand in c.children().skip(1) {
                if let Some(Int(i)) = Scalar::parse(operand)
                    && i.abs() < 1_000_000_000_000
                {
                    for k in [i, i - 1, i + 1] {
                        if candidates.len() < 6 && !candidates.contains(&k) {
                            candidates.push(k);
                        }
                    }
                }
            }
        }
        let mut out = json!({});
        for i in candidates {
            if let Some((v @ (Null | Int(_) | Bool(_)), _)) =
                trace(f, &[Int(i)], &Map::new(), false, 0)
            {
                out[format!("{}={i}", p.name)] = v.json();
            }
        }
        (out != json!({}) && out.to_string().len() <= 240).then_some(out)
    })
    .unwrap_or_default()
}
fn example(f: N, text: &str) -> Option<(Vec<Scalar>, Scalar)> {
    let cap = re!(
        r"^\x60?(\w+\(.{0,300}\))\x60? (returns|produces|->|raises) \x60?([^\x60#]{1,90}?)\x60?\.?$"
    )
    .captures(text)?;
    let inputs = expression(&cap[1], |call| {
        if call.func().id() == f.name() {
            bind(f, call, Scalar::parse)
        } else {
            None
        }
    })?;
    let expected = if &cap[2] == "raises" && re!(r"^\w+Error$").is_match(&cap[3]) {
        Error(cap[3].into())
    } else {
        expression(&cap[3], Scalar::parse)?
    };
    Some((inputs, expected))
}
/// Require a unique source citation and a concrete call or two counts in matching units.
fn documented(f: N, raw: &str) -> Option<(Vec<Scalar>, Scalar)> {
    let links = re!(r"\[[^\[\]\n]{1,200}\]\([-./\w]+#L[1-9]\d{0,8}(?:-L[1-9]\d{0,8})?\)");
    let cells: Vec<_> = raw.trim().trim_matches('|').split('|').collect();
    let text = match cells.as_slice() {
        [left, right]
            if matches!(
                links.replace_all(left, "").trim().to_lowercase().as_str(),
                "" | "and"
            ) =>
        {
            right.trim()
        }
        [s] if links.find(s)?.start() == 0 => {
            s[links.find(s)?.end()..].trim_start_matches([':', ' '])
        }
        _ => return None,
    };
    let (sentence, rest) = text.split_once(". ").unwrap_or((text, ""));
    if re!(r"(?i)\b(?:except|only|unless|if|when|previously|instead|however)\b").is_match(rest) {
        return None;
    }
    let Some(c) =
        re!(r"^(\w+) (\w+) (\w+) and (\w+) (\w+) (\w+) (?:produce|return) \x60(\w+)\x60\.?$")
            .captures(sentence)
    else {
        return example(f, text);
    };
    fn number(word: &str) -> Option<Scalar> {
        if re!(r"^[0-9]{1,9}$").is_match(word) {
            return Some(Int(word.parse().ok()?));
        }
        let n = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five"
            .split(' ')
            .position(|w| w.eq_ignore_ascii_case(word))?;
        Some(Int(n as i128))
    }
    let params = f.params();
    if c[3] != c[6] || c[2] == c[5] || params.len() != 2 {
        return None;
    }
    let args = Map::from([(&c[2], number(&c[1])?), (&c[5], number(&c[4])?)]);
    Some((
        params
            .iter()
            .map(|p| args.get(p.name).cloned())
            .collect::<Option<_>>()?,
        Str(c[7].into()),
    ))
}
/// Extract literal expected results and explicit exception assertions.
fn assertion(stmt: N) -> Option<(N, Scalar)> {
    let test = stmt.at(0);
    match stmt.kind() {
        "assert_statement" if test.is("call") => Some((test, Bool(true))),
        "assert_statement" if test.is("not_operator") => Some((test.at(0), Bool(false))),
        "assert_statement" if test.is("comparison_operator") && test.children().count() == 2 => {
            let value = Scalar::parse(test.at(1))?;
            (test.op(0) == "==" || test.op(0) == "is" && matches!(value, Null | Bool(_)))
                .then_some((test.at(0), value))
        }
        "call"
            if stmt.func().text() == "self.assertEqual"
                && stmt.arguments().children().count() == 2 =>
        {
            Some((
                stmt.arguments().at(0),
                Scalar::parse(stmt.arguments().at(1))?,
            ))
        }
        "with_statement" if test.children().count() == 1 && stmt.body().children().count() == 1 => {
            let ctx = test.at(0).field("value");
            let ex = ctx.arguments().at(0).id();
            (matches!(ctx.func().text(), "pytest.raises" | "self.assertRaises")
                && ctx.args().len() == 1
                && ex.ends_with("Error"))
            .then(|| (stmt.body().at(0), Error(ex.into())))
        }
        _ => None,
    }
}

type Claim = (Scalar, Vec<Value>);
/// Group documentation and tests by resolved function and typed arguments.
/// Compare each group to one traced result, keeping all supporting locations.
pub(super) fn check(repo: &Repo, modules: &Map<&Path, Module>, a: &mut Audit) {
    let mut claims: Map<(&Path, &str, Vec<Scalar>), Vec<Claim>> = Map::new();
    let mut positions = Map::new();
    for m in modules.values() {
        for (&name, &f) in &m.helpers {
            positions.insert((m.path, f.line()), f);
            if f.line() > 1
                && let Some(line) = m.lines[f.line() - 2].strip_prefix('#')
                && let Some((args, v)) = example(f, line.trim())
            {
                claims
                    .entry((m.path, name, args))
                    .or_default()
                    .push((v, vec![site(m.path, f.line() - 1, "comment")]));
            }
            for line in f.doc().line()..f.doc().end() {
                if let Some(prompt) = m.lines[line - 1].trim().strip_prefix(">>> ")
                    && let Some((args, v)) =
                        example(f, &format!("{prompt} returns {}", m.lines[line].trim()))
                {
                    claims.entry((m.path, name, args)).or_default().push((
                        v,
                        vec![
                            site(m.path, line, "doctest call"),
                            site(m.path, line + 1, "doctest output"),
                        ],
                    ));
                }
            }
        }
    }
    let mut linked: Map<_, Vec<_>> = Map::new();
    for (doc, line, raw, target, row) in super::super::repository::citations(repo) {
        if let Some(&f) = positions.get(&(Path::new(target), row)) {
            linked
                .entry((doc, line, raw))
                .or_default()
                .push((Path::new(target), f));
        }
    }
    for ((doc, line, raw), targets) in linked {
        if let &[(path, f)] = targets.as_slice()
            && let Some((args, v)) = documented(f, raw)
        {
            claims
                .entry((path, f.name(), args))
                .or_default()
                .push((v, vec![site(doc, line, "documentation")]));
        }
    }
    for m in modules
        .values()
        .filter(|m| m.test && !m.names.contains_key("*"))
    {
        let globals = imports(repo, m.path, m.source, m.tree.node.unwrap());
        for f in m
            .tree
            .walk()
            .filter(|f| f.sync() && !f.decorated() && f.name().starts_with("test"))
        {
            let locals = bound_names(f.node.unwrap(), m.source);
            let mut available = globals.clone();
            available.retain(|k, _| !locals.contains_key(k.split('.').next().unwrap()));
            available.extend(imports(repo, m.path, m.source, f.node.unwrap()));
            for stmt in f.body().children() {
                let Some((call, v)) = assertion(stmt) else {
                    continue;
                };
                if !call.is("call") {
                    continue;
                }
                let target = call.func().text();
                let (key, attr) = target.rsplit_once('.').unwrap_or((target, ""));
                let Some((path, member, line)) = available.get(key) else {
                    continue;
                };
                if *line >= call.line() || member.is_none() == attr.is_empty() {
                    continue;
                }
                let Some(src) = modules.get(path.as_path()) else {
                    continue;
                };
                let Some(&callee) = src.helpers.get(member.as_deref().unwrap_or(attr)) else {
                    continue;
                };
                if let Some(args) = bind(callee, call, Scalar::parse) {
                    claims
                        .entry((src.path, callee.name(), args))
                        .or_default()
                        .push((
                            v,
                            vec![
                                site(m.path, call.line(), "test assertion"),
                                site(m.path, *line, "import"),
                            ],
                        ));
                }
            }
        }
    }
    for ((path, name, args), items) in claims {
        let m = &modules[path];
        let f = m.helpers[name];
        let subject = format!(
            "{name}({})",
            args.iter().map(Scalar::repr).collect::<Vec<_>>().join(", ")
        );
        let sites = |role: &str| {
            items
                .iter()
                .filter(|(_, r)| r[0]["role"] == role)
                .map(|(v, r)| (v, &r[0]))
                .collect::<Vec<_>>()
        };
        let checks = sites("test assertion");
        let checks = checks
            .into_iter()
            .filter(|(v, _)| !matches!(v, Error(_)))
            .collect::<Vec<_>>();
        if repo.health
            && checks.len() > 1
            && checks.iter().all(|(v, _)| v.same(checks[0].0))
            && checks.iter().any(|(v, _)| *v != checks[0].0)
        {
            let first = checks[0].1;
            let rest = checks[1..]
                .iter()
                .map(|(_, r)| format!("{}:{}", r["path"].as_str().unwrap(), r["line"]))
                .collect::<Vec<_>>()
                .join(", ");
            if a.health["hygiene"].is_null() {
                a.health["hygiene"] = json!([]);
            }
            if let Some(arr) = a.health["hygiene"].as_array_mut() {
                arr.push(json!({"rule":"test-expectations","path":first["path"],"line":first["line"],"message":format!("Different expected results for the same inputs to {name}. Compare setup and state with {rest}.")}));
            }
        }
        let docs = sites("documentation");
        if docs.len() > 1
            && docs.iter().any(|(_, r)| r["path"] != docs[0].1["path"])
            && !matches!(docs[0].0, Error(_))
            && docs.iter().all(|(v, _)| v.same(docs[0].0))
        {
            let mut refs = docs.iter().map(|(_, r)| (*r).clone()).collect::<Vec<_>>();
            refs.push(site(path, f.line(), "function"));
            let detail = docs
                .iter()
                .map(|(v, r)| format!("{} expects {}", r["path"].as_str().unwrap(), v.repr()))
                .collect::<Vec<_>>()
                .join(", ");
            compare(
                a,
                "document-case-result",
                &subject,
                docs.iter().all(|(v, _)| *v == docs[0].0),
                format!("For {subject}, {detail}. Check version and scope."),
                refs,
                Some(path),
            );
        }
        let Some((actual, steps)) = trace(f, &args, &m.helpers, !m.names.contains_key("int"), 0)
        else {
            continue;
        };
        let raised = matches!(actual, Error(_)) || items.iter().any(|(v, _)| matches!(v, Error(_)));
        if items.iter().any(|(v, _)| {
            matches!((&actual,v),(Error(x),Error(y)) if x!=y) || (!raised && !actual.same(v))
        }) {
            continue;
        }
        let rule = if raised {
            "python-case-exception"
        } else {
            "python-case-result"
        };
        let mut refs = items
            .iter()
            .flat_map(|(_, r)| r.iter().cloned())
            .collect::<Vec<_>>();
        refs.push(site(path, f.line(), "function"));
        for (i, &line) in steps.iter().enumerate() {
            refs.push(site(
                path,
                line,
                if i + 1 == steps.len() {
                    "implementation"
                } else if positions.contains_key(&(path, line)) {
                    "delegate"
                } else {
                    "branch"
                },
            ));
        }
        a.count(rule);
        if items.iter().all(|(v, _)| *v == actual) {
            a.links.push(
                json!({"rule":rule,"subject":subject,"evidence":refs,"result":actual.json()}),
            );
        } else {
            let mut seen = Set::new();
            let expectations = items
                .iter()
                .map(|(v, r)| format!("{} expects {}", r[0]["role"].as_str().unwrap(), v.repr()))
                .filter(|s| seen.insert(s.clone()))
                .collect::<Vec<_>>()
                .join(", ");
            a.finding(rule, &subject, format!("For {subject}, {expectations}. The traced outcome is {}. Check the binding and intended result.", actual.repr()), refs, "review", Some(path), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_circuit_and_abstention() {
        let s = "def f(x): return x < 5 or unknown()";
        assert_eq!(outcome(s, &json!(4)), Some(json!(true)));
        assert_eq!(outcome(s, &json!(5)), None);
        assert!(
            outcome("def f(x): return True if x else False", &json!(false)) == Some(json!(false))
        );
        assert_eq!(outcome("def f(x): return x == 1", &json!(true)), None);
    }
}
