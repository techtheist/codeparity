//! Attach contiguous comments and explicit docstrings to syntax in the same scope.
//! Test only closed literal, signature and guard claims. Unattached text is retained.
use super::*;
mod values;
use values::{boundary, guard, literal};

fn function(n: N) -> bool {
    matches!(
        n.kind(),
        "function_item"
            | "function_definition"
            | "method_declaration"
            | "constructor_declaration"
            | "function_declaration"
            | "method_definition"
            | "arrow_function"
    )
}
fn declaration(n: N) -> bool {
    matches!(
        n.kind(),
        "const_item"
            | "static_item"
            | "assignment"
            | "let_declaration"
            | "variable_declarator"
            | "field_declaration"
            | "enum_variant"
    )
}
fn branch(n: N) -> bool {
    matches!(
        n.kind(),
        "if_statement" | "if_expression" | "while_statement" | "while_expression"
    )
}
fn scope(n: N) -> bool {
    function(n)
        || matches!(
            n.kind(),
            "class_declaration" | "class_definition" | "impl_item" | "mod_item" | "struct_item"
        )
}
/// The original grammar labeled every standalone Python string expression
/// as documentation, even after another statement in the same block.
pub(super) fn docstring(n: N) -> bool {
    n.kind() == "expression_statement"
        && n.0.named_child_count() == 1
        && n.0.named_child(0).is_some_and(|c| c.kind() == "string")
        && n.parent()
            .is_some_and(|p| matches!(p.kind(), "module" | "block"))
}
fn note(n: N) -> bool {
    matches!(n.kind(), "line_comment" | "block_comment" | "comment") || docstring(n)
}
fn start(n: N) -> usize {
    if function(n) || declaration(n) {
        n.symbol().unwrap_or(n).row()
    } else {
        n.row()
    }
}
fn unwrap(mut n: N) -> Option<N> {
    if n.kind() == "block" && !n.s().starts_with('{') {
        n = *n.children().first()?;
    }
    if matches!(n.kind(), "export_statement" | "decorated_definition") {
        n = n.f("declaration").or_else(|| n.f("definition"))?;
    }
    if matches!(
        n.kind(),
        "field_declaration"
            | "lexical_declaration"
            | "variable_declaration"
            | "local_variable_declaration"
    ) && n.f("name").is_none()
    {
        let mut vars = n.code().filter(|c| c.kind() == "variable_declarator");
        let v = vars.next()?;
        return vars.next().is_none().then_some(v);
    }
    if n.kind() == "expression_statement" {
        n = *n.children().first()?;
    }
    Some(n)
}

type Attachment<'a> = (&'static str, N<'a>);
fn attach<'a>(
    n: N<'a>,
    following: &HashMap<usize, Attachment<'a>>,
    rust: bool,
) -> Option<Attachment<'a>> {
    let parent = n.parent()?;
    if docstring(n) {
        return Some(("documentation", parent.parent()?));
    }
    let raw = n.s();
    if rust
        && ((raw.starts_with("///") && !raw.starts_with("////"))
            || (raw.starts_with("/**") && !raw.starts_with("/***")))
    {
        let mut next = n.next()?;
        while next.kind() == "attribute_item" {
            next = next.next()?;
        }
        if note(next) {
            next = following.get(&next.0.id())?.1;
        }
        return Some(("documentation", next));
    }
    if raw.starts_with("//!") || raw.starts_with("/*!") {
        return None;
    }
    let row = n.row();
    let index = n.0.start_byte();
    if !n
        .1
        .get(index - n.0.start_position().column..index)?
        .trim()
        .is_empty()
    {
        if (branch(parent) || function(parent)) && start(parent) == row {
            return Some(("trailing", parent));
        }
        if let Some(prev) = n.prev().filter(|p| p.end() == row && !note(*p)) {
            if function(prev) && start(prev) > row {
                return None;
            }
            return Some(("trailing", unwrap(prev)?));
        }
        if matches!(parent.kind(), "block" | "statement_block") && parent.row() == row {
            let head = parent.parent()?;
            if branch(head) || function(head) {
                return Some(("trailing", head));
            }
        }
        return None;
    }
    let mut nxt = n.next()?;
    if nxt.row() != n.end() + 1 {
        return None;
    }
    if note(nxt) {
        return following
            .get(&nxt.0.id())
            .copied()
            .filter(|(k, _)| *k != "trailing");
    }
    if nxt.0.start_position().column != n.0.start_position().column {
        return None;
    }
    // Rust keeps outer attributes as siblings of the annotated item.
    // Field attributes are separate list entries and must not capture the field.
    if rust
        && !matches!(
            parent.kind(),
            "field_declaration_list" | "enum_variant_list"
        )
    {
        while nxt.kind() == "attribute_item" {
            nxt = nxt.next()?;
        }
    }
    Some((
        if raw.starts_with("/**") {
            "documentation"
        } else {
            "leading"
        },
        unwrap(nxt)?,
    ))
}
pub(super) fn attachments(
    root: N<'_>,
    rust: bool,
    python: bool,
) -> Vec<(N<'_>, &'static str, Option<N<'_>>)> {
    let notes: Vec<_> = root
        .walk()
        .filter(|n| {
            matches!(n.kind(), "comment" | "line_comment" | "block_comment")
                || python && docstring(*n)
        })
        .collect();
    let mut following = HashMap::new();
    for &n in notes.iter().rev() {
        if let Some(target) = attach(n, &following, rust) {
            following.insert(n.0.id(), target);
        }
    }
    notes
        .into_iter()
        .map(|n| match following.get(&n.0.id()) {
            Some(&(k, t)) => (n, k, Some(t)),
            None => (n, "unresolved", None),
        })
        .collect()
}
fn context(n: N) -> String {
    if n.kind() == "attribute_item"
        && let Some(owner) = std::iter::successors(n.next(), |s| s.next())
            .find(|c| !note(*c) && c.kind() != "attribute_item")
            .filter(|s| scope(*s))
    {
        return context(owner);
    }
    let mut names = std::iter::once(n)
        .chain(n.parents())
        .filter(|p| scope(*p) || p.0 == n.0 && declaration(*p))
        .filter_map(|p| p.symbol().or_else(|| p.f("type")))
        .map(N::s)
        .filter(|s| s.len() <= 100)
        .collect::<Vec<_>>();
    names.reverse();
    names.join(".")
}
fn clean(raw: &str) -> &str {
    let raw = raw.trim();
    let s = re!(r#"^(?:/{2,3}|/\*+|\*|#|[rRuU]?(?:'{3}|"{3}))\s*"#)
        .find(raw)
        .map_or(raw, |m| &raw[m.end()..]);
    s.strip_suffix("*/")
        .unwrap_or(s)
        .trim()
        .trim_matches(['\'', '"'])
        .trim()
}
fn param_name(n: N) -> Option<N> {
    match n.kind() {
        "identifier" => Some(n),
        "typed_parameter" => n.code().next(),
        "list_splat_pattern" | "dictionary_splat_pattern" | "rest_pattern" | "spread_parameter" => {
            None
        }
        _ => n.f("left").or_else(|| n.symbol()),
    }
}
fn parameters(n: N<'_>) -> Option<BTreeSet<&str>> {
    let Some(params) = n.f("parameters") else {
        return n
            .f("parameter")
            .filter(|p| p.kind() == "identifier")
            .map(|p| BTreeSet::from([p.s()]));
    };
    let mut out = BTreeSet::new();
    for arg in params.code() {
        if matches!(arg.kind(), "keyword_separator" | "positional_separator") || note(arg) {
            continue;
        }
        if arg.kind() == "self_parameter" {
            out.insert("self");
            continue;
        }
        let name = param_name(arg)?;
        if name.kind() != "identifier" {
            return None;
        }
        out.insert(name.s());
    }
    Some(out)
}
fn rewritten(n: N, name: &str, value: &str) -> bool {
    if n.kind() != "function_definition" {
        return false;
    }
    n.f("body").into_iter().flat_map(N::code).any(|stmt| {
        if stmt.kind() != "if_statement"
            || !stmt
                .field("condition")
                .split_once("==")
                .is_some_and(|(l, r)| l.trim() == name && r.trim() == value)
        {
            return false;
        }
        stmt.f("consequence")
            .into_iter()
            .flat_map(N::code)
            .filter_map(unwrap)
            .any(|a| a.kind() == "assignment" && a.field("left") == name)
    })
}

struct Check(&'static str, String, usize, Option<bool>, String);
fn function_checks(
    n: N,
    label: &str,
    claim: &str,
    documented: Option<&(String, String, usize)>,
) -> Vec<Check> {
    let mut out = vec![];
    let param=re!(r"^@(?:param|arg|argument)\s+(?:\{[^{}]+\}\s+)?(?:([a-zA-Z_]\w*)|\[([A-Za-z_]\w*)(?:=(-?\d+(?:\.\d+)?|true|false))?\])(?:[:\s]|$)").captures(claim);
    if let Some((name, description)) =
        documented
            .map(|(s, d, _)| (s.as_str(), d.clone()))
            .or_else(|| {
                param.as_ref().map(|m| {
                    (
                        m.get(1).or_else(|| m.get(2)).unwrap().as_str(),
                        m.get(3)
                            .map_or_else(String::new, |c| format!("Default: {}", c.as_str())),
                    )
                })
            })
    {
        let params = parameters(n);
        if let Some(names) = &params {
            let list = if names.is_empty() {
                "no named parameters".to_string()
            } else {
                names.iter().copied().collect::<Vec<_>>().join(", ")
            };
            out.push(Check(
                "comment-param",
                format!("{label}/{name}"),
                start(n),
                Some(!names.contains(name)),
                format!("{label} documents parameter {name}. Its signature lists {list}."),
            ));
        }
        if params.map_or(n.kind() == "function_definition", |set| set.contains(name))
            && !description.is_empty()
        {
            for arg in n.f("parameters").into_iter().flat_map(N::code) {
                let Some(value) = arg.f("value").or_else(|| arg.f("right")) else {
                    continue;
                };
                if value.s().len() > 32 || param_name(arg).map(N::s) != Some(name) {
                    continue;
                }
                if let Some((stated, mismatch)) =
                    doc_params::literal_default(&description, value.s())
                {
                    if mismatch && rewritten(n, name, value.s()) {
                        continue;
                    }
                    out.push(Check("comment-param-default",format!("{label}/{name}"),value.row(),Some(mismatch),format!("{label} documents a default of {stated} for {name}. The signature uses {}.",value.s())));
                }
            }
        }
    }
    if !claim.to_ascii_lowercase().contains("return") {
        return out;
    }
    let Some(body) = n.f("body") else { return out };
    let mut stmts = body.code().filter(|s| !note(*s));
    let Some(stmt) = stmts.next().filter(|s| s.s().len() <= 60) else {
        return out;
    };
    if stmts.next().is_some() {
        return out;
    }
    if let Some(m) =
        re!(r"(?i)^(?:always )?returns?\s+(?:always )?(true|false|none|null|undefined)\.?$")
            .captures(&claim.replace('`', ""))
    {
        if let Some(v) =
            re!(r"^(?:return\s+)?(True|False|true|false|None|null|undefined);?$").captures(stmt.s())
        {
            out.push(Check(
                "comment-return",
                label.into(),
                stmt.row(),
                Some(!m[1].eq_ignore_ascii_case(&v[1])),
                format!(
                    "{label} documents a return of {}. Its only body statement returns {}.",
                    &m[1], &v[1]
                ),
            ));
        }
    } else if let Some(check) = boundary(n, label, claim, stmt) {
        out.push(check);
    }
    out
}

fn anchor_range(n: N, rust: bool, trailing: bool) -> (&'static str, usize) {
    if rust && n.kind() == "attribute_item" {
        // A trailing comment cites just the adjacent attribute, even in a stack.
        return (
            if trailing {
                "attribute_item"
            } else {
                "attributes"
            },
            n.row(),
        );
    }
    if n.kind() == "string" && n.parent().is_some_and(docstring) {
        return ("docstring", n.row());
    }
    if rust && !function(n) && !declaration(n) {
        let outer = n
            .parent()
            .filter(|p| p.kind() == "expression_statement")
            .unwrap_or(n);
        let first = std::iter::successors(outer.prev(), |v| v.prev())
            .take_while(|v| {
                v.kind() == "attribute_item"
                    || v.s().starts_with("///") && !v.s().starts_with("////")
                    || v.s().starts_with("/**") && !v.s().starts_with("/***")
            })
            .last()
            .map_or(n.row(), N::row);
        let kind = if matches!(
            n.kind(),
            "block"
                | "if_expression"
                | "match_expression"
                | "loop_expression"
                | "while_expression"
                | "for_expression"
        ) && first < n.row()
        {
            "block_expression_with_attribute"
        } else {
            n.kind()
        };
        return (kind, first);
    }
    (n.kind(), start(n))
}

#[test]
fn trailing_rust_attribute_is_its_own_anchor() {
    let src = "#[test]\n#[ignore] // Needs a local service\nfn integration() {}";
    let tree = parse(Path::new("lib.rs"), src).unwrap();
    let notes = attachments(N(tree.root_node(), src), true, false);
    let (_, placement, target) = notes[0];
    assert_eq!(placement, "trailing");
    assert_eq!(
        anchor_range(target.unwrap(), true, true),
        ("attribute_item", 2)
    );
}

pub(super) fn analyze(a: &mut Audit, path: &Path, root: N) -> Vec<(String, Value, Value)> {
    let mut links = vec![];
    let mut ranges = HashMap::new();
    for (n, kind, target) in attachments(root, ext(path) == "rs", ext(path) == "py") {
        *a.comment_stats.entry(kind.into()).or_default() += 1;
        let label = target.map(context).unwrap_or_default();
        let raw = n.s().trim_end_matches(['\n', '\r']);
        let anchor = target.map(|t| {
            let (kind, line) = *ranges
                .entry((t.0.id(), kind == "trailing"))
                .or_insert_with(|| anchor_range(t, ext(path) == "rs", kind == "trailing"));
            json!({"kind":kind,"line":line,"end_line":t.end(),"symbol":label})
        });
        a.comment_map.push(json!({"path":path,"line":n.row(),"end_line":n.end(),"text":raw,"placement":kind,"target":anchor}));
        let Some(t) = target else { continue };
        if t.end() <= start(t) + 1
            && !scope(t)
            && let Some(owner) = t
                .parents()
                .find(|p| scope(*p) || p.kind() == "function_expression")
            && (function(owner) || owner.kind() == "function_expression")
        {
            a.review_scopes
                .insert((path.to_owned(), n.row()), (start(owner), owner.end()));
        }
        let mut params = HashMap::new();
        if docstring(n)
            && t.kind() == "function_definition"
            && !t.parent().is_some_and(|p| {
                p.kind() == "decorated_definition"
                    && p.code()
                        .any(|c| re!(r"^@(?:\w+\.)*(?:property|cached_property)$").is_match(c.s()))
            })
        {
            for (i, name, desc, offset) in doc_params::declarations(raw) {
                params.insert(i, (name, desc, offset));
            }
        }
        for (i, fragment) in raw.lines().enumerate() {
            if fragment.chars().count() > 512 {
                continue;
            }
            let line = i + n.row();
            let claim = clean(fragment);
            if ext(path) == "rs" && kind == "documentation" {
                for m in re!(r"\[`([a-z][a-z0-9]*_\w+)(?:\(\))?`\]").captures_iter(claim) {
                    if !claim[m.get(0).unwrap().end()..].starts_with(['[', '(']) {
                        links.push((
                            m[1].into(),
                            site(path, line, "Rustdoc link"),
                            site(path, start(t), "documented declaration"),
                        ));
                    }
                }
            }
            let checks = if let Some(init) = t.f("value").filter(|v| {
                t.kind() == "variable_declarator"
                    && matches!(v.kind(), "arrow_function" | "function_expression")
            }) {
                function_checks(init, &label, claim, None)
            } else if declaration(t) {
                literal(t, &label, claim).into_iter().collect()
            } else if branch(t) {
                guard(t, &label, claim).into_iter().collect()
            } else if function(t) {
                function_checks(t, &label, claim, params.get(&i))
            } else {
                continue;
            };
            for Check(rule, subject, row, mismatch, message) in checks {
                let Some(mismatch) = mismatch else {
                    if a.health["inconclusive"].is_null() {
                        a.health["inconclusive"] = json!([]);
                    }
                    a.health["inconclusive"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!([path, line]));
                    continue;
                };
                let offset = if rule == "comment-param-default" {
                    params.get(&i).map_or(0, |t| t.2)
                } else {
                    0
                };
                compare(
                    a,
                    rule,
                    &subject,
                    vec![
                        site(path, line + offset, "comment"),
                        site(path, row, "implementation"),
                    ],
                    mismatch.then_some(message),
                );
            }
        }
    }
    links
}
