//! Compare Go failure messages with their triggering guard and Java Spring path
//! variables with explicit class and method route templates.
use super::*;

fn go_owner(guard: N<'_>) -> Option<(&str, &str)> {
    let mut receiver = None;
    for n in guard
        .parents()
        .filter(|n| matches!(n.kind(), "function_declaration" | "func_literal"))
    {
        let m = re!(r"^\((\w+)\s+\*testing\.T\)$").captures(n.field("parameters"))?;
        let receiver = *receiver.get_or_insert(m.get(1)?.as_str());
        if n.kind() == "function_declaration" {
            let name = n.field("name");
            return name.starts_with("Test").then_some((name, receiver));
        }
    }
    None
}
fn diagnostic<'a>(guard: N<'a>, receiver: &str, variable: &str) -> Option<(&'a str, usize)> {
    let mut block = guard.f("consequence")?;
    if let Some(list) = block.code().next().filter(|m| m.kind() == "statement_list") {
        block = list;
    }
    let mut body = block.code();
    let stmt = body.next()?;
    if body.next().is_some() || stmt.kind() != "expression_statement" {
        return None;
    }
    let call = stmt.code().next()?;
    if call.kind() != "call_expression"
        || !matches!(
            call.field("function").strip_prefix(receiver)?,
            ".Errorf" | ".Fatalf"
        )
    {
        return None;
    }
    let mut args = call.f("arguments")?.code();
    let format = args.next()?;
    if args.next()?.s() != variable
        || args.next().is_some()
        || format.kind() != "interpreted_string_literal"
    {
        return None;
    }
    let message = format.s().trim_matches('"');
    if message.contains('\\') {
        return None;
    }
    let primary = re!(
        r#"(?i)^(?:expected|want) (0|[1-9][0-9]{0,17}|true|false|nil|""|[A-Za-z_]\w*\.Err\w+), got %[dsfv][.!]?$"#
    );
    let alternate = re!(
        r#"(?i)^[^%,]*%[dsfv](?: [a-z]+)?, (?:want|expected) (0|[1-9][0-9]{0,17}|true|false|nil|""|[A-Za-z_]\w*\.Err\w+)[.!]?$"#
    );
    let m = primary
        .captures(message)
        .or_else(|| alternate.captures(message))?;
    Some((m.get(1)?.as_str(), format.row()))
}
pub(super) fn go(path: &Path, root: N, a: &mut Audit) {
    let imports: HashSet<_> = root
        .walk()
        .filter(|n| n.kind() == "import_spec")
        .map(N::s)
        .collect();
    if !imports.contains("\"testing\"") {
        return;
    }
    for guard in root.walk().filter(|n| n.kind() == "if_statement") {
        let Some(cond) = guard.f("condition") else {
            continue;
        };
        let Some(m) = re!(
            r#"^([a-zA-Z_]\w*)\s*!=\s*(0|[1-9][0-9]{0,17}|true|false|nil|""|[A-Za-z_]\w*\.Err\w+)$"#
        )
        .captures(cond.s())
        .or_else(|| {
            re!(r"^!errors\.Is\((\w+),\s*(\w+\.Err\w+)\)$")
                .captures(cond.s())
                .filter(|_| imports.contains("\"errors\""))
        }) else {
            continue;
        };
        let Some((name, receiver)) = go_owner(guard) else {
            continue;
        };
        let (var, required) = (&m[1], &m[2]);
        let Some((stated, line)) = diagnostic(guard, receiver, var) else {
            continue;
        };
        let label = if let Some(init) = guard.f("initializer") {
            if init.kind() != "short_var_declaration"
                || init.field("left") != var
                || !re!(r"^[\w.]+(?:\(\))?$").is_match(init.field("right"))
            {
                continue;
            }
            init.field("right")
        } else {
            var
        };
        let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
        let mut stated = if matches!(stated.to_lowercase().as_str(), "true" | "false" | "nil") {
            stated.to_lowercase()
        } else {
            stated.to_string()
        };
        if required == "\"\"" && digits(&stated) {
            stated = format!("\"{stated}\"");
        } else if required != stated
            && !(digits(required) && digits(&stated)
                || matches!(
                    (required, stated.as_str()),
                    ("true", "false") | ("false", "true")
                )
                || (required == "nil" || stated == "nil")
                    && (stated.contains(".Err") || required.contains(".Err")))
        {
            continue;
        }
        let rule = "go-test-diagnostic";
        let subject = format!("{name}/{label}");
        let refs = vec![
            site(path, line, "failure message"),
            site(path, cond.row(), "test guard"),
        ];
        a.count(rule);
        if required == stated {
            a.links
                .push(json!({"rule":rule,"subject":subject,"evidence":refs}));
        } else {
            a.finding(rule,subject,format!("{name} checks {label} against {required}, but its failure message says to expect {stated}."),refs,"disagreement",None,None);
        }
    }
}
fn annotations(n: N) -> impl Iterator<Item = N> {
    n.code()
        .filter(|c| c.kind() == "modifiers")
        .flat_map(N::code)
        .filter(|c| matches!(c.kind(), "annotation" | "marker_annotation"))
}
fn mapping(n: N<'_>) -> Option<(&str, Option<N<'_>>)> {
    let Some(ann) = annotations(n).find(|c| {
        matches!(
            c.field("name"),
            "GetMapping"
                | "PostMapping"
                | "DeleteMapping"
                | "PutMapping"
                | "PatchMapping"
                | "RequestMapping"
        )
    }) else {
        return Some(("", None));
    };
    let path = if let Some(args) = ann.f("arguments") {
        re!(r#"^\(\s*(?:(?:path|value)\s*=\s*)?"([\w{}/.\-]*)"\s*\)$"#)
            .captures(args.s())?
            .get(1)?
            .as_str()
    } else {
        ""
    };
    Some((path, Some(ann)))
}
pub(super) fn spring(path: &Path, root: N, a: &mut Audit) {
    for cls in root.walk().filter(|c| c.kind() == "class_declaration") {
        let Some((prefix, parent)) = mapping(cls) else {
            continue;
        };
        for method in cls
            .f("body")
            .into_iter()
            .flat_map(N::code)
            .filter(|c| c.kind() == "method_declaration")
        {
            let Some((suffix, Some(route))) = mapping(method) else {
                continue;
            };
            let uri = format!(
                "{}/{}",
                prefix.trim_end_matches('/'),
                suffix.trim_start_matches('/')
            );
            for param in method
                .f("parameters")
                .into_iter()
                .flat_map(N::code)
                .filter(|p| !p.field("type").starts_with("Map"))
            {
                for binding in annotations(param).filter(|c| c.field("name") == "PathVariable") {
                    let variable = if let Some(args) = binding.f("arguments") {
                        let Some(m) = re!(r#"^\(\s*(?:(?:name|value)\s*=\s*)?"(\w+)"\s*\)$"#)
                            .captures(args.s())
                        else {
                            continue;
                        };
                        m.get(1).unwrap().as_str()
                    } else {
                        param.field("name")
                    };
                    a.count("spring-path");
                    if !uri.contains(&format!("{{{variable}}}")) {
                        let mut refs = vec![
                            site(path, binding.row(), "binding"),
                            site(path, route.row(), "route"),
                        ];
                        if let Some(parent) = parent {
                            refs.push(site(path, parent.row(), "prefix"));
                        }
                        a.finding(
                            "spring-path",
                            format!("{}/{variable}", method.field("name")),
                            format!(
                                "Required path variable {variable} has no placeholder in {uri}."
                            ),
                            refs,
                            "disagreement",
                            None,
                            None,
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn spring_variable_in_class_prefix_is_visible_to_the_method() {
    let audit = fixture(&[(
        "App.java",
        r#"import org.springframework.web.bind.annotation.*;
@RequestMapping("/{team}") class App {
    @GetMapping("/tasks") void list(@PathVariable String team, @PathVariable String missing) {}
}"#,
    )]);
    assert_eq!(audit.checks["spring-path"], 2);
    let finding = audit.items.values().next().unwrap();
    assert_eq!(finding["subject"], "list/missing");
    assert_eq!(finding["evidence"][2]["line"], 2);
}

#[test]
fn go_diagnostics_are_checked_against_the_guard() {
    let audit = fixture(&[(
        "api_test.go",
        r#"package api
import "testing"
func TestCount(t *testing.T) {
   if n != 2 { t.Errorf("expected 3, got %d", n) }
   if ok != true { t.Errorf("expected true, got %v", ok) }
}"#,
    )]);
    assert_eq!(audit.checks["go-test-diagnostic"], 2);
    assert_eq!(
        audit.items.values().next().unwrap()["subject"],
        "TestCount/n"
    );
    assert_eq!(audit.links[0]["subject"], "TestCount/ok");
}
