//! Compare attached English contracts with a bounded witness or one explicit
//! implementation pattern. Preserve directionality of “if” and “only if”.
use super::super::syntax::doc_params;
use super::*;
use Scalar::*;
use cases::{cmp, eval, trace};
type Result = (&'static str, bool, String, Vec<usize>);
fn literal(s: &str) -> Option<Scalar> {
    match s.to_ascii_lowercase().as_str() {
        "true" => Some(Bool(true)),
        "false" => Some(Bool(false)),
        "none" => Some(Null),
        _ => expression(s, Scalar::parse),
    }
}
/// Trace explicit sentinel values and both sides of integer interval endpoints.
fn edge(m: &Module, f: N, s: &str) -> Option<Result> {
    let [param] = *f.params().as_slice() else {
        return None;
    };
    if let Some(c) =
        re!(r"(?i)^returns? (.+?) (?:if|when) (\w+) is (None|(?:an? |the )?empty string)$")
            .captures(s)
        && &c[2] == param.name
    {
        let v = if c[3].eq_ignore_ascii_case("None") {
            Null
        } else {
            Str(String::new())
        };
        let (actual, steps) = trace(f, std::slice::from_ref(&v), &m.helpers, false, 0)?;
        return (actual != literal(&c[1])?).then(|| {
            (
                "python-sentinel-result",
                false,
                format!("{}({}) gives {}", f.name(), v.repr(), actual.repr()),
                steps,
            )
        });
    }
    let c = re!(r"(?i)^returns? (true|false) (if|when|only if|if and only if) (\w+) is between (-?\d{1,12}) and (-?\d{1,12}),? (inclusive|exclusive)$").captures(s)?;
    if &c[3] != param.name {
        return None;
    }
    let (lo, hi) = (c[4].parse::<i128>().ok()?, c[5].parse::<i128>().ok()?);
    if lo >= hi {
        return None;
    }
    for n in [lo, hi, lo + 1, hi - 1, lo - 1, hi + 1] {
        let inside = if c[6].eq_ignore_ascii_case("inclusive") {
            lo <= n && n <= hi
        } else {
            lo < n && n < hi
        };
        if inside && c[2].eq_ignore_ascii_case("only if")
            || !inside && matches!(c[2].to_lowercase().as_str(), "if" | "when")
        {
            continue;
        }
        if let Some((Bool(b), steps)) = trace(f, &[Int(n)], &m.helpers, false, 0)
            && (b == c[1].eq_ignore_ascii_case("true")) != inside
        {
            return Some((
                "python-range-endpoint",
                false,
                format!("{}({n}) gives {}", f.name(), Bool(b).repr()),
                steps,
            ));
        }
    }
    None
}
/// Enumerate up to 64 typed witnesses. Absence of a counterexample proves nothing.
fn samples(test: N, params: &[&str]) -> Option<Vec<Vec<Scalar>>> {
    let mut domains: Map<_, Vec<_>> = Map::new();
    if params.len() > 4
        || params.iter().copied().collect::<Set<_>>()
            != test
                .walk()
                .filter(|x| x.is("identifier"))
                .map(N::id)
                .collect()
    {
        return None;
    }
    for n in test.walk().filter(|n| n.is("comparison_operator")) {
        let key = n.at(0).id();
        if !params.contains(&key) || n.children().count() != 2 {
            return None;
        }
        let values = domains.entry(key).or_default();
        for v in match Scalar::parse(n.at(1))? {
            Int(i) => vec![Int(i), Int(i - 1), Int(i + 1)],
            s @ Str(_) => vec![s],
            Bool(_) => vec![Bool(true), Bool(false)],
            _ => return None,
        } {
            if !values.is_empty() && !v.same(&values[0]) {
                return None;
            }
            if !values.contains(&v) && values.len() < 6 {
                values.push(v);
            }
        }
    }
    let mut rows = vec![vec![]];
    for p in params {
        let values = domains
            .remove(p)
            .unwrap_or_else(|| vec![Bool(true), Bool(false)]);
        let mut next = vec![];
        for row in rows {
            for value in &values {
                if next.len() >= 64 {
                    break;
                }
                let mut tuple = row.clone();
                tuple.push(value.clone());
                next.push(tuple);
            }
        }
        rows = next;
    }
    Some(rows)
}
/// Check exception, state and compound-condition claims on the same concrete input.
fn witness(m: &Module, f: N, s: &str) -> Option<Result> {
    let params = f.params().into_iter().map(|p| p.name).collect::<Vec<_>>();
    if params == ["state", "event"]
        && let Some(c) =
            re!(r#"(?i)^transitions? from ['"](\w+)['"] to ['"](\w+)['"] on ['"](\w+)['"]$"#)
                .captures(s)
    {
        let (Str(v), rows) = trace(
            f,
            &[Str(c[1].into()), Str(c[3].into())],
            &m.helpers,
            false,
            0,
        )?
        else {
            return None;
        };
        return (v != c[2]).then(|| {
            (
                "python-state-transition",
                false,
                format!(
                    "{}({}, {}) returns {}",
                    f.name(),
                    quote(&c[1]),
                    quote(&c[3]),
                    quote(&v)
                ),
                rows,
            )
        });
    }
    let c = re!(
        r"(?i)^(?:returns? (true|false)|raises? (\w+Error)) (if and only if|when|only if|if) (.+)$"
    )
    .captures(s)?;
    let condition = re!(r#"\b(\w+) is (['"][^'"]+['"])"#).replace_all(&c[4], "$1 == $2");
    expression(&condition, |test| {
        let expected = if let Some(e) = c.get(2) {
            Error(e.as_str().into())
        } else {
            Bool(c[1].eq_ignore_ascii_case("true"))
        };
        let rule = if c.get(2).is_some() {
            "python-exception"
        } else if test.is("boolean_operator") {
            "python-compound-condition"
        } else if params
            .iter()
            .any(|p| matches!(*p, "event" | "state" | "status"))
        {
            "python-state-transition"
        } else {
            return None;
        };
        for inputs in samples(test, &params)? {
            let args = params.iter().copied().zip(inputs.iter().cloned()).collect();
            let Some(Bool(applies)) = eval(test, &args, &mut vec![], false, 0) else {
                continue;
            };
            let Some((actual, rows)) = trace(f, &inputs, &m.helpers, false, 0) else {
                continue;
            };
            if (c.get(2).is_none() && !matches!(actual, Bool(_)))
                || matches!(actual, Error(_)) && actual != expected
            {
                continue;
            }
            let direction = c[3].to_lowercase();
            if (applies && actual != expected && direction != "only if")
                || (!applies
                    && actual == expected
                    && matches!(direction.as_str(), "only if" | "if and only if"))
            {
                let args = inputs
                    .iter()
                    .map(Scalar::repr)
                    .collect::<Vec<_>>()
                    .join(", ");
                return Some((
                    rule,
                    false,
                    format!("{}({args}) gives {}", f.name(), actual.repr()),
                    rows,
                ));
            }
        }
        None
    })
}
/// Select a literal return for an explicitly named OS or Python minor version.
fn platform(stmts: &[N], s: &str) -> Option<Result> {
    let c = re!(r"(?i)^On (Linux|Windows|macOS|Python \d{1,2}\.\d{1,2}),? returns? (.+)$")
        .captures(s)?;
    let guard = stmts[0];
    let cond = guard.field("condition");
    if !guard.is("if_statement") || !cond.is("comparison_operator") || cond.children().count() != 2
    {
        return None;
    }
    let target = c[1].to_lowercase();
    let (lhs, rhs) = (cond.at(0), cond.at(1));
    let matches = if let Some(v) = target.strip_prefix("python ") {
        if !re!(r"^sys\.version_info\[\s*:\s*2\s*\]$").is_match(lhs.text())
            || !rhs.is("tuple")
            || rhs.children().count() != 2
        {
            return None;
        }
        let (a, b) = v.split_once('.')?;
        cmp(
            (a.parse().ok()?, b.parse().ok()?),
            cond.op(0),
            (
                Scalar::parse(rhs.at(0))?.integer()?,
                Scalar::parse(rhs.at(1))?.integer()?,
            ),
        )?
    } else {
        if lhs.text() != "sys.platform" {
            return None;
        }
        cmp(
            match target.as_str() {
                "linux" => "linux",
                "windows" => "win32",
                _ => "darwin",
            },
            cond.op(0),
            rhs.string()?.as_str(),
        )?
    };
    let branch = if matches {
        guard.field("consequence").children().collect::<Vec<_>>()
    } else if guard.field("alternative").some() {
        guard.field("alternative").body().children().collect()
    } else {
        stmts[1..].to_vec()
    };
    let [ret] = *branch.as_slice() else {
        return None;
    };
    if !ret.is("return_statement") {
        return None;
    }
    let value = Scalar::parse(ret.at(0))?;
    let want = literal(&c[2])?;
    value.same(&want).then(|| {
        (
            "python-platform-result",
            value == want,
            format!("On {} the selected return is {}", &c[1], value.repr()),
            vec![guard.line(), ret.line()],
        )
    })
}
/// Follow only unconditional writes or mutations before uncertain control flow.
fn effects(stmts: &[N], params: &[&str], s: &str) -> Option<Result> {
    let c =
        re!(r"(?i)^(?:does not|never) (?:modify|modifies|mutate|mutates|change|changes) (\w+)$")
            .captures(s);
    let lower = s.to_lowercase();
    let readonly = matches!(
        lower.as_str(),
        "read only"
            | "read-only"
            | "this operation is read-only"
            | "does not write to disk"
            | "never writes to disk"
    );
    if !readonly && c.is_none() {
        return None;
    }
    let input = |name: &str| {
        params.contains(&name)
            && (matches!(lower.as_str(), "read only" | "read-only")
                || c.as_ref().is_some_and(|m| &m[1] == name))
    };
    for &stmt in stmts {
        let result = |s| Some(("python-side-effect", false, s, vec![stmt.line()]));
        if matches!(
            stmt.kind(),
            "assignment" | "augmented_assignment" | "delete_statement"
        ) {
            let t = stmt.at(0);
            if matches!(t.kind(), "subscript" | "attribute") && input(t.at(0).id()) {
                return result(format!("writes to {}", t.at(0).id()));
            }
            break;
        }
        let ret = stmt.is("return_statement");
        let call = if ret { stmt.at(0) } else { stmt };
        if !call.is("call") {
            break;
        }
        let owner = call.receiver().id();
        let method = call.method();
        if input(owner)
            && matches!(
                method,
                "append"
                    | "extend"
                    | "clear"
                    | "update"
                    | "remove"
                    | "pop"
                    | "sort"
                    | "add"
                    | "reverse"
            )
        {
            return result(format!("calls {owner}.{method} on the input"));
        }
        if readonly && matches!(method, "write_text" | "write_bytes" | "unlink" | "touch") {
            return result(format!("calls {method}"));
        }
        if ret {
            break;
        }
    }
    None
}
/// Check duplicate keys, sort direction and uniqueness against a direct built-in call.
fn collection(m: &Module, stmt: N, params: &[&str], s: &str) -> Option<Result> {
    let call = stmt.at(0);
    let op = call.func().id();
    let [arg] = *call.args().as_slice() else {
        return None;
    };
    if !stmt.is("return_statement") || !params.contains(&arg.id()) || m.names.contains_key(op) {
        return None;
    }
    let rows = vec![stmt.line()];
    if op == "dict"
        && call.keywords().next().is_none()
        && re!(r"(?i)^(?:rejects? duplicate keys|keeps? (?:the )?first value for duplicate keys)$")
            .is_match(s)
    {
        return Some(("python-duplicate-keys", false, "dict([('k', 1), ('k', 2)]) keeps the last value, 2. Check whether duplicate pairs can reach this call".into(), rows));
    }
    if op == "sorted"
        && let Some(c) = re!(r"(?i)^returns? (?:the )?(?:(?:items|values|results|elements) )?(?:sorted )?(?:in )?(ascending|descending) order$").captures(s)
    {
        let reverse = match call.keywords().count() {
            0 => false,
            1 => match Scalar::parse(call.kw("reverse"))? {
                Bool(b) => b,
                _ => return None,
            },
            _ => return None,
        };
        let dir = if reverse { "descending" } else { "ascending" };
        return Some(("python-order", c[1].eq_ignore_ascii_case(dir), format!("sorted selects {dir} order"), rows));
    }
    if matches!(op, "list" | "tuple" | "sorted" | "set" | "frozenset") && call.keywords().next().is_none() && re!(r"(?i)^(?:returns? (?:only )?(unique|distinct|deduplicated) (?:items|values|results|elements)|removes duplicates)$").is_match(s) {
        let ok = matches!(op, "set" | "frozenset");
        let detail = if ok { "removes repeated values" } else { "preserves both copies for input [1, 1]" };
        return Some(("python-uniqueness", ok, format!("{op} {detail}"), rows));
    }
    None
}
/// Resolve shared keys in two-source merges and nested default lookups.
fn precedence(stmt: N, params: &[&str], s: &str) -> Option<Result> {
    let c = re!(r"(?i)^(?:the )?(environment(?: variables)?|config(?:uration)?) (?:overrides?|takes precedence over) (?:the )?(environment(?: variables)?|config(?:uration)?)$").captures(s)?;
    if !stmt.is("return_statement") {
        return None;
    }
    let source = |n: N| match n.text() {
        "os.environ" => Some("environment"),
        name @ ("config" | "configuration") if params.contains(&name) => Some("config"),
        _ => None,
    };
    let getter = |n: N| {
        if n.keywords().next().is_some() {
            None
        } else if n.func().text() == "os.getenv" {
            Some("environment")
        } else if n.method() == "get" {
            source(n.receiver())
        } else {
            None
        }
    };
    let v = stmt.at(0);
    let (first, last) = match v.kind() {
        "call" => {
            let [key, inner] = *v.args().as_slice() else {
                return None;
            };
            if !(1..=2).contains(&inner.args().len())
                || key.string()? != inner.args()[0].string()?
            {
                return None;
            }
            (getter(inner)?, getter(v)?)
        }
        "dictionary"
            if v.children().count() == 2 && v.children().all(|n| n.is("dictionary_splat")) =>
        {
            (source(v.at(0).at(0))?, source(v.at(1).at(0))?)
        }
        "binary_operator" if v.op(0) == "|" => (source(v.at(0))?, source(v.at(1))?),
        _ => return None,
    };
    let desired = if c[1].to_lowercase().starts_with("env") {
        "environment"
    } else {
        "config"
    };
    if first == last || c[2].to_lowercase().starts_with(&desired[..3]) {
        return None;
    }
    Some((
        "python-config-precedence",
        desired == last,
        format!("The implementation gives {last} priority on shared keys"),
        vec![stmt.line()],
    ))
}

/// Count attempts including the first call and normalize request timeout units.
fn timing(m: &Module, stmts: &[N], s: &str) -> Option<Result> {
    let stmt = stmts[0];
    if stmt.is("for_statement") && !m.names.contains_key("range") {
        let c = re!(r"(?i)^(?:(?:makes |tries |up to |makes up to )?(\d{1,6}) (?:total )?attempts|retries (?:up to )?(\d{1,6}) times)$").captures(s)?;
        let iter = stmt.field("right");
        if iter.func().text() != "range"
            || iter.arguments().children().count() != 1
            || stmt.field("alternative").some()
            || stmt.body().children().count() != 1
        {
            return None;
        }
        let n = Scalar::parse(iter.arguments().at(0))?.integer()?;
        if n <= 0 {
            return None;
        }
        let action = stmt.body().at(0);
        let claim = if let Some(retries) = c.get(2) {
            retries.as_str().parse::<i128>().ok()? + 1
        } else {
            c[1].parse().ok()?
        };
        let summary = if action.is("call") && c.get(1).is_some() {
            format!("The loop schedules {n} attempts")
        } else if action.is("try_statement")
            && action.children().count() == 2
            && action.at(1).is("except_clause")
            && action.body().children().count() == 1
            && action.body().at(0).is("return_statement")
            && action.body().at(0).at(0).is("call")
            && (stmts.len() == 1 || stmts.len() == 2 && stmts[1].is("raise_statement"))
        {
            let handler = action.at(1).children().last()?;
            if handler.children().count() != 1
                || !matches!(
                    handler.at(0).kind(),
                    "pass_statement" | "continue_statement"
                )
            {
                return None;
            }
            format!("The loop permits {n} attempts including the first call")
        } else {
            return None;
        };
        return Some(("python-attempts", n == claim, summary, vec![stmt.line()]));
    }
    let c =
        re!(r"(?i)^(?:request )?timeout(?: is| of|:)? (\d{1,8}) ?(seconds?|s|ms|milliseconds?)$")
            .captures(s)?;
    let call = if stmt.is("return_statement") {
        stmt.at(0)
    } else {
        stmt
    };
    if !matches!(call.receiver().id(), "requests" | "httpx")
        || !m.imported(call.receiver().id())
        || !matches!(
            call.method(),
            "get" | "put" | "post" | "patch" | "delete" | "request"
        )
        || call.keywords().any(|k| k.name().is_empty())
    {
        return None;
    }
    let kws = call
        .keywords()
        .filter(|k| k.name() == "timeout")
        .collect::<Vec<_>>();
    let [kw] = *kws.as_slice() else { return None };
    let n = Scalar::parse(kw.field("value"))?.integer()?;
    let scale = if c[2].to_lowercase().starts_with('m') {
        1000
    } else {
        1
    };
    let stated = c[1].parse::<i128>().ok()?;
    (n > 0).then(|| {
        (
            "python-timeout",
            n * scale == stated,
            format!("The request sets timeout to {n} seconds"),
            vec![kw.line()],
        )
    })
}
/// Follow a literal default through a sentinel rewrite and direct return or forwarding call.
fn effective<'a>(f: N<'a>, stmts: &[N<'a>]) -> Option<(&'a str, Scalar, Vec<usize>)> {
    let [guard, ret] = *stmts else { return None };
    let cond = guard.field("condition");
    let key = cond.at(0).id();
    let call = ret.at(0);
    let forwarded = !call.func().id().is_empty()
        && call.arguments().children().count() == 1
        && call.kw(key).id() == key;
    if key.is_empty()
        || !ret.is("return_statement")
        || (!forwarded && call.id() != key)
        || !guard.is("if_statement")
        || !cond.is("comparison_operator")
        || cond.children().count() != 2
        || !matches!(cond.op(0), "is" | "==")
        || guard.field("alternative").some()
    {
        return None;
    }
    let assign = guard.field("consequence").at(0);
    if !assign.is("assignment")
        || assign.field("left").id() != key
        || guard.field("consequence").children().count() != 1
    {
        return None;
    }
    let default = Scalar::parse(f.params().into_iter().find(|p| p.name == key)?.default)?;
    if default != Scalar::parse(cond.at(1))? || cond.op(0) == "is" && default != Null {
        return None;
    }
    Some((
        key,
        Scalar::parse(assign.field("right"))?,
        vec![guard.line(), assign.line(), ret.line()],
    ))
}
pub(super) fn check(m: &Module, a: &mut Audit) {
    for (&name, &f) in &m.helpers {
        let stmts = f.statements();
        if stmts.is_empty() {
            continue;
        }
        let params = f.params().into_iter().map(|p| p.name).collect::<Vec<_>>();
        let doc = f.doc();
        let mut emit = |line, claim: &str, (rule, ok, detail, steps): Result| {
            let mut refs = vec![
                site(m.path, line, "claim"),
                site(m.path, f.line(), "function"),
            ];
            let mut seen = Set::new();
            refs.extend(
                steps
                    .into_iter()
                    .filter(|&n| seen.insert(n))
                    .map(|n| site(m.path, n, "implementation")),
            );
            compare(
                a,
                rule,
                &format!("{name}/{claim}"),
                ok,
                format!("{name} documents “{claim}”. {detail}."),
                refs,
                Some(m.path),
            );
        };
        if doc.some()
            && let Some((key, value, steps)) = effective(f, &stmts)
        {
            for (offset, arg, desc, extra) in doc_params::declarations(doc.text()) {
                if arg == key
                    && let Some((stated, mismatch)) =
                        doc_params::literal_default(&desc, &value.repr())
                {
                    emit(
                        doc.line() + offset + extra,
                        &format!("{key} defaults to {stated}"),
                        (
                            "python-effective-default",
                            !mismatch,
                            format!("The omitted argument resolves to {}", value.repr()),
                            steps.clone(),
                        ),
                    );
                }
            }
        }
        let mut claims = vec![];
        if f.line() > 1
            && let Some(c) = m.lines[f.line() - 2].strip_prefix('#')
        {
            claims.push((f.line() - 1, c.trim()));
        }
        if doc.some() {
            for line in doc.line()..=doc.end() {
                let mut text = m.lines[line - 1].trim();
                if line == doc.line() {
                    text = text.strip_prefix(doc.at(0).text()).unwrap_or(text);
                }
                if line == doc.end() {
                    text = text
                        .strip_suffix(doc.at(0).text().trim_start_matches(['r', 'R', 'u', 'U']))
                        .unwrap_or(text);
                }
                claims.push((line, text.trim()));
            }
        }
        for (line, raw) in claims {
            if !(4..=240).contains(&raw.chars().count()) {
                continue;
            }
            let clean = raw.replace('\x60', "");
            let s = clean.strip_suffix('.').unwrap_or(&clean);
            if !re!(r"(?i)^(?:return|raise|reject|keep|transition|on|does|never|read|this|removes|the|environment|config|makes|tries|up|retries|request|timeout|\d)").is_match(s) {
                continue;
            }
            let result = edge(m, f, s)
                .or_else(|| witness(m, f, s))
                .or_else(|| {
                    if m.imported("sys") {
                        platform(&stmts, s)
                    } else {
                        None
                    }
                })
                .or_else(|| effects(&stmts, &params, s))
                .or_else(|| {
                    if stmts.len() == 1 {
                        collection(m, stmts[0], &params, s)
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    if stmts.len() == 1 && m.imported("os") {
                        precedence(stmts[0], &params, s)
                    } else {
                        None
                    }
                })
                .or_else(|| timing(m, &stmts, s));
            if let Some(found) = result {
                emit(line, s, found);
            }
        }
    }
}

#[test]
fn endpoints_respect_implication() {
    let s = "def ok(x): return 1 <= x < 5";
    let tree = parse(Path::new("mod.py"), s).unwrap();
    let m = Module::new(Path::new("mod.py"), s, tree.root_node());
    let f = m.helpers["ok"];
    assert!(edge(&m, f, "Returns True if x is between 1 and 5 inclusive").is_some());
    assert!(edge(&m, f, "Returns True only if x is between 1 and 5 inclusive").is_none());
}
