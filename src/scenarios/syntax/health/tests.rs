//! Recognize test bodies and separate assertion operands from setup calls,
//! diagnostic formatting arguments and calls through delegated Python helpers.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Call {
    pub target: (PathBuf, String),
    pub line: usize,
    pub assertion: Option<usize>,
    pub negative: bool,
    pub value: String,
    pub arguments: Vec<(String, python::Origin)>,
    pub returned: bool,
}
pub(super) struct Test {
    path: PathBuf,
    label: String,
    line: usize,
    pub ignored: bool,
    checked: bool,
    calls: Vec<Call>,
    hash: String,
}
pub(super) fn definition(n: N<'_>) -> Option<(N<'_>, &str, bool)> {
    if matches!(n.kind(), "arrow_function" | "function_expression") {
        let p = n.parent()?;
        if p.kind() == "arguments"
            && let Some(call) = p.parent().filter(|c| c.kind() == "call_expression")
        {
            let name = call.field("function");
            if re!(r"^(?:test|it)(?:\.(?:only|skip|todo))?$").is_match(name) {
                return Some((call, name, true));
            }
        }
        if p.kind() != "variable_declarator" {
            return None;
        }
        return Some((p, p.field("name"), false));
    }
    Some((n, n.field("name"), false))
}
pub(super) fn classify(
    path: &Path,
    n: N,
    body: N,
    label: &str,
    js_test: bool,
) -> (bool, bool, bool) {
    let first = match ext(path) {
        "rs" => n.attrs().first().copied().unwrap_or(n),
        "py" => n
            .parent()
            .filter(|p| p.kind() == "decorated_definition")
            .unwrap_or(n),
        _ => n,
    };
    let head =
        n.1.get(first.0.start_byte()..body.0.start_byte())
            .unwrap_or_default();
    let (test, public) = match ext(path) {
        "py" => (
            label.starts_with("test") && test_path(path),
            !label.starts_with('_'),
        ),
        "rs" => (
            re!(r"#\[\s*(?:\w+::)?test\b").is_match(head),
            re!(r"\bpub\s+(?:async\s+)?fn\b").is_match(head),
        ),
        "java" => {
            let marked = n
                .code()
                .filter(|m| m.kind() == "modifiers")
                .flat_map(N::code)
                .any(|c| {
                    matches!(c.kind(), "annotation" | "marker_annotation")
                        && matches!(
                            c.field("name").rsplit('.').next(),
                            Some("Test" | "RepeatedTest" | "ParameterizedTest")
                        )
                });
            (
                marked || test_path(path) && label.starts_with("test"),
                re!(r"\bpublic\b").is_match(head),
            )
        }
        "go" => (
            path.to_string_lossy().ends_with("_test.go") && label.starts_with("Test"),
            label.starts_with(char::is_uppercase),
        ),
        _ => (
            js_test,
            n.parent().is_some_and(|p| {
                p.kind() == "export_statement"
                    || p.kind() == "variable_declarator"
                        && p.parents()
                            .nth(1)
                            .is_some_and(|g| g.kind() == "export_statement")
            }),
        ),
    };
    let ignored = re!(r"#\[ignore\b|@(?:Ignore|Disabled)\b|@[\w.]*skip(?:if|If)?\b").is_match(head)
        || js_test && (label.ends_with(".skip") || label.ends_with(".todo"));
    (test, ignored, public)
}
fn negative(text: &str) -> bool {
    re!(r"\b(?:raises|assertRaises|assertThrows|toThrow|expectException|is_err|unwrap_err|should_panic)\b").is_match(text)
}
fn assertion(name: &str) -> bool {
    re!(r"^(?:assert\w*|expect|verify|require|should|raises|fail|isEqualTo|to\w+Error)$")
        .is_match(name)
}
fn calls(path: &Path, body: N) -> (bool, Vec<Call>) {
    let mut calls = vec![];
    let mut checked = false;
    let mut pending = HashMap::new();
    for n in body.walk() {
        if n.kind() == "assert_statement" {
            checked = true;
        }
        if n.kind() == "macro_invocation"
            && re!(r"^(?:debug_)?assert(?:_eq|_ne)?!\s*\(").is_match(n.s())
        {
            checked = true;
            let Some(tree) = n.code().last() else {
                continue;
            };
            let tokens = tree.all();
            let mut operands =
                if n.field("macro").ends_with("_eq") || n.field("macro").ends_with("_ne") {
                    2
                } else {
                    1
                };
            for (pos, t) in tokens.windows(2).enumerate() {
                let (child, args) = (t[0], t[1]);
                if child.kind() == "," {
                    operands -= 1;
                    if operands == 0 {
                        break;
                    }
                }
                if child.kind() == "identifier"
                    && args.kind() == "token_tree"
                    && args.s().starts_with('(')
                {
                    let val = args
                        .s()
                        .trim_start_matches('(')
                        .trim_end_matches(')')
                        .split(',')
                        .next()
                        .unwrap()
                        .trim();
                    let target = if pos > 0 && tokens[pos - 1].kind() == "." {
                        format!(".{}", child.s())
                    } else {
                        child.s().to_string()
                    };
                    calls.push(Call {
                        target: (path.into(), target),
                        line: child.row(),
                        assertion: Some(n.row()),
                        negative: negative(n.s()),
                        value: val.into(),
                        ..Default::default()
                    });
                }
            }
            continue;
        }
        let Some(target) = call_target(n).map(N::s) else {
            continue;
        };
        let tail = target.rsplit(['.', ':']).next().unwrap();
        if assertion(tail)
            || ext(path) == "go" && matches!(tail, "Error" | "Errorf" | "Fatal" | "Fatalf")
        {
            checked = true;
            continue;
        }
        if !re!(r"^[\w.:]+$").is_match(target) {
            continue;
        }
        let mut call = Call {
            target: (path.into(), target.into()),
            line: n.row(),
            value: n
                .f("arguments")
                .and_then(|args| args.code().next())
                .map_or("", N::s)
                .into(),
            ..Default::default()
        };
        for p in n.parents().take_while(|p| p.0 != body.0) {
            if p.kind() == "assert_statement"
                || call_target(p).is_some_and(|t| assertion(t.s().rsplit('.').next().unwrap()))
            {
                call.assertion = Some(p.row());
                call.negative = negative(p.s());
                break;
            }
            if matches!(p.kind(), "with_statement" | "try_statement")
                && negative(p.s().lines().next().unwrap_or_default())
            {
                call.assertion = Some(p.row());
                call.negative = true;
                break;
            }
            if ext(path) == "go" && p.kind() == "if_statement" {
                if p.f("condition")
                    .is_some_and(|cond| n.0.end_byte() <= cond.0.end_byte())
                    && re!(r"\bt\.(?:Errorf?|Fatalf?)\(").is_match(p.s())
                {
                    call.assertion = Some(p.row());
                }
                break;
            }
        }
        if let Some(parent) = n.parent().filter(|p| {
            matches!(
                p.kind(),
                "assignment" | "variable_declarator" | "let_declaration"
            )
        }) && let Some(var) = parent
            .symbol()
            .filter(|v| re!(r"^[A-Za-z_]\w*$").is_match(v.s()))
        {
            pending.insert(var.s(), calls.len());
        }
        calls.push(call);
    }
    if !pending.is_empty() {
        for pair in body.children().windows(2) {
            let (l, r) = (pair[0], pair[1]);
            if !re!(r"^(?:self\.)?(?:assert\w*|expect)\b").is_match(r.s()) {
                continue;
            }
            for m in re!(r"[a-zA-Z_]\w*").find_iter(r.s()) {
                if let Some(&index) = pending.get(m.as_str()) {
                    let call = &mut calls[index];
                    if (l.row()..=l.end()).contains(&call.line)
                        && l.s().split_once('=').is_some_and(|(s, _)| {
                            s.split(':')
                                .next()
                                .unwrap()
                                .trim_end()
                                .ends_with(m.as_str())
                        })
                    {
                        call.assertion = Some(r.row());
                        call.negative = negative(r.s());
                    }
                }
            }
        }
    }
    (checked, calls)
}
pub(super) fn collect(
    path: &Path,
    body: N,
    line: usize,
    label: &str,
    mut ignored: bool,
    py: &Python,
) -> Test {
    let (checked, calls) = if ext(path) == "py" {
        if let Some(r) = py.tests.get(&(path.into(), line)) {
            ignored |= r.skipped;
            (r.assertion.is_some(), r.calls.clone())
        } else {
            (false, vec![])
        }
    } else {
        calls(path, body)
    };
    Test {
        path: path.into(),
        label: label.into(),
        line,
        ignored,
        checked,
        calls,
        hash: digest(body.s()),
    }
}
impl Inventory {
    pub(super) fn match_tests(&mut self) {
        let mut seen = HashMap::new();
        for test in &self.tests {
            let path = &test.path;
            let label = &test.label;
            let line = test.line;
            if test.ignored {
                self.hygiene.push(issue(
                    "ignored-test",
                    path,
                    line,
                    &format!("{label} is marked skipped or ignored."),
                ));
                continue;
            }
            let mut checked = test.checked;
            if let Some(root) = self.aliases.tests.get(&(path.clone(), line)) {
                let (delegated, traces) = self.aliases.traces(path, root);
                checked |= !delegated.is_empty();
                self.delegated.extend(delegated);
                for (call, evidence, asserted) in traces {
                    if let Some(i) = self.resolve(&call.target.0, &call.target.1) {
                        let key = if asserted {
                            "indirect_assertions"
                        } else {
                            "indirect_tests"
                        };
                        let items = self.products[i].row[key].as_array_mut().unwrap();
                        if !items.contains(&evidence) {
                            items.push(evidence);
                        }
                    }
                }
            }
            if !checked {
                self.hygiene.push(issue(
                    "no-assertion",
                    path,
                    line,
                    &format!("No assertion recognized in {label}. Check delegated assertions."),
                ));
            }
            if let Some(previous) = seen.insert(&test.hash, format!("{}:{line}", path.display()))
                && !test.calls.is_empty()
            {
                self.hygiene.push(issue(
                    "duplicate-test",
                    path,
                    line,
                    &format!("Same test body as {previous}. Check setup and inputs."),
                ));
            }
            for call in &test.calls {
                let Some(i) = self.resolve(&call.target.0, &call.target.1) else {
                    continue;
                };
                let p = &mut self.products[i];
                let site = loc(path, call.line);
                let tests = p.row["tests"].as_array_mut().unwrap();
                if !tests.contains(&site) {
                    tests.push(site.clone());
                }
                if call.assertion.is_some() {
                    p.push("assertions", site.clone());
                    if call.negative {
                        p.push("negative", site);
                    }
                    if re!(r"^[-+]?[0-9]{1,15}$").is_match(&call.value)
                        && let Ok(value) = call.value.parse::<i64>()
                    {
                        for bound in p.row["boundaries"].as_array_mut().unwrap() {
                            if bound["value"] == value {
                                bound["tested"] = json!(true);
                            }
                        }
                    }
                }
                p.tests.insert(test.hash.clone());
            }
        }
        for i in 0..self.products.len() {
            let p = &self.products[i];
            if !p.has("tests") {
                continue;
            }
            let called = p
                .calls
                .iter()
                .filter_map(|c| self.resolve(p.path(), c))
                .collect::<Vec<_>>();
            let source = loc(p.path(), p.line());
            for j in called {
                if j != i && !self.products[j].has("tests") {
                    self.products[j].push("indirect", source.clone());
                }
            }
        }
    }
}

#[test]
fn rust_assert_operands_exclude_diagnostic_arguments() {
    let audit = fixture(&[(
        "lib.rs",
        r#"fn read() -> i32 { 2 }
fn detail() -> i32 { 3 }
#[test] fn example(){ assert_eq!(read(), 1, "{}", detail()); }"#,
    )]);
    let functions = &audit.health["functions"];
    assert_eq!(functions[0]["assertions"][0]["line"], 3);
    assert_eq!(functions[1]["tests"], json!([]));
}
