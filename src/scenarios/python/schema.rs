//! Compare registered block inputs/outputs with the generator implementation,
//! and optional command descriptors with the wrapped Python signature.
use super::super::syntax::doc_params;
use super::*;
/// Check optional JSONSchema entries against required Python arguments.
fn command(m: &Module, f: N, a: &mut Audit) {
    let Some(dec) = f.decorators().next() else {
        return;
    };
    if f.decorators().count() != 1
        || dec.func().id() != "command"
        || dec.keywords().any(|k| k.name().is_empty())
        || dec.args().iter().any(|n| n.is("list_splat"))
    {
        return;
    }
    let mut candidates = dec
        .keywords()
        .filter(|k| k.name() == "parameters")
        .map(|k| k.field("value"))
        .collect::<Vec<_>>();
    if dec.args().len() == 3 {
        candidates.push(dec.args()[2]);
    }
    let [spec] = *candidates.as_slice() else {
        return;
    };
    if !spec.is("dictionary") {
        return;
    }
    let mut keys = Map::new();
    for pair in spec.children() {
        let Some(key) = pair.field("key").string() else {
            return;
        };
        if keys.insert(key, pair.field("value")).is_some() {
            return;
        }
    }
    for p in f.params() {
        let Some(&value) = keys.get(p.name) else {
            continue;
        };
        if value.func().id() != "JSONSchema"
            || value
                .keywords()
                .any(|k| matches!(k.name(), "" | "default" | "default_factory"))
            || value.keywords().filter(|k| k.name() == "required").count() != 1
            || !value.kw("required").is("false")
        {
            continue;
        }
        let mut refs = vec![
            site(
                m.path,
                value.kw("required").line(),
                "optional command parameter",
            ),
            site(m.path, p.line, "Python signature"),
        ];
        let mut detail = String::new();
        if !p.default.some() && f.doc().some() {
            for (offset, key, desc, extra) in doc_params::declarations(f.doc().text()) {
                if key == p.name
                    && let Some(c) = doc_params::DEFAULT.captures(&desc)
                {
                    refs.push(site(
                        m.path,
                        f.doc().line() + offset + extra,
                        "documented default",
                    ));
                    detail = format!(" Its docstring gives a default of {}.", &c[1]);
                }
            }
        }
        compare(
            a,
            "command-optional",
            &format!("{}/{}", f.name(), p.name),
            p.default.some(),
            format!(
                "{} marks {} optional but its Python signature requires that argument.{detail} Check whether the wrapper supplies it.",
                f.name(),
                p.name
            ),
            refs,
            None,
        );
    }
}
fn base(cls: N, name: &str) -> bool {
    let bases = cls.field("superclasses");
    cls.is("class_definition")
        && !cls.decorated()
        && bases.children().count() == 1
        && bases.at(0).id() == name
}
fn fields(cls: N<'_>) -> Option<Map<&str, N<'_>>> {
    if !base(cls, "BlockSchema") {
        return None;
    }
    let mut fields = Map::new();
    for stmt in cls.body().children() {
        if stmt.is("string") {
            continue;
        }
        let key = stmt.field("left").id();
        if !stmt.is("assignment")
            || !stmt.field("type").some()
            || key.is_empty()
            || fields.insert(key, stmt).is_some()
        {
            return None;
        }
        let v = stmt.field("right");
        if v.some()
            && (v.func().id() != "SchemaField"
                || !v.args().is_empty()
                || v.keywords()
                    .any(|k| k.name().is_empty() || k.name().contains("alias")))
        {
            return None;
        }
    }
    (!fields.is_empty()).then_some(fields)
}
/// Trace the omitted input through its None branch to one yielded value.
fn fallback(
    m: &Module,
    name: &str,
    run: N,
    reference: N,
    fields: &Map<&str, N>,
    outputs: &[(String, N)],
    a: &mut Audit,
) {
    let Some(arg) = run.params().get(1).map(|p| p.name) else {
        return;
    };
    let mut reads = Map::new();
    for stmt in run
        .body()
        .children()
        .filter(|n| n.is("assignment") && !n.field("type").some())
    {
        let key = stmt.field("left").id();
        let Some(field) = fields.get(key) else {
            continue;
        };
        reads.remove(key);
        let expr = stmt.field("right");
        let access = |n: N| {
            n.is("attribute") && n.field("object").id() == arg && n.field("attribute").id() == key
        };
        if access(expr) {
            reads.insert(key, stmt.line());
            continue;
        }
        let guard = expr.at(1);
        let other = expr.at(2).id();
        if !expr.is("conditional_expression")
            || !access(expr.at(0))
            || !guard.is("comparison_operator")
            || guard.op(0) != "is not"
            || !access(guard.at(0))
            || !guard.at(1).is("none")
            || guard.children().count() != 2
            || !reads.contains_key(other)
        {
            continue;
        }
        let v = field.field("right");
        let desc = v.kw("description");
        if !v.kw("default").is("none") || desc.line() != desc.end() {
            continue;
        }
        let Some(description) = desc.string() else {
            continue;
        };
        let Some(c) = re!(r"(?i)\bIf (?:not provided|omitted), \x60?(\w+)\x60? will be used[.]?$")
            .captures(&description)
        else {
            continue;
        };
        if !reads.contains_key(&c[1]) {
            continue;
        }
        let uses = outputs
            .iter()
            .filter(|(_, n)| n.line() > stmt.line() && n.at(1).id() == key)
            .collect::<Vec<_>>();
        let [(_, usage)] = uses.as_slice() else {
            continue;
        };
        if run.body().scope().any(|n| {
            n.line() > stmt.line() && n.line() <= usage.line() && n.field("left").id() == key
        }) {
            continue;
        }
        let refs = vec![
            site(m.path, desc.line(), "field description"),
            site(m.path, expr.line(), "None fallback"),
            site(m.path, reference.line(), "registered input schema"),
            site(m.path, reads[other], "fallback input"),
            site(m.path, usage.line(), "yielded value"),
        ];
        compare(
            a,
            "schema-field-fallback",
            &format!("{name}/{key}"),
            &c[1] == other,
            format!(
                "For omitted {key}, the description promises {}. The None branch selects {other} for the yielded value.",
                &c[1]
            ),
            refs,
            None,
        );
    }
}
/// Compare emitted names with a uniquely registered output schema.
fn block(m: &Module, cls: N, a: &mut Audit) {
    let mut members = Map::new();
    for n in cls
        .body()
        .children()
        .map(N::definition)
        .filter(|n| matches!(n.kind(), "class_definition" | "function_definition"))
    {
        if members.insert(n.name(), n).is_some() {
            return;
        }
    }
    let (Some(&run), Some(&init)) = (members.get("run"), members.get("__init__")) else {
        return;
    };
    if members.contains_key("execute")
        || run.decorated()
        || !run.text().starts_with("async")
        || !init.sync()
        || init.decorated()
    {
        return;
    }
    let [call] = *init.statements().as_slice() else {
        return;
    };
    if call.func().text() != "super().__init__"
        || !call.args().is_empty()
        || call
            .keywords()
            .any(|k| matches!(k.name(), "" | "block_type" | "webhook_config"))
        || call.keywords().map(N::name).collect::<Set<_>>().len() != call.keywords().count()
    {
        return;
    }
    let outputs = run
        .body()
        .scope()
        .filter(|n| n.is("yield"))
        .map(|n| n.at(0))
        .filter(|n| matches!(n.kind(), "tuple" | "expression_list") && n.children().count() == 2)
        .filter_map(|n| {
            let key = n.at(0).string()?;
            re!(r"^[a-zA-Z_]\w*$").is_match(&key).then_some((key, n))
        })
        .collect::<Vec<_>>();
    let name = cls.name();
    for attr in ["input_schema", "output_schema"] {
        let reference = call.kw(attr);
        if !["self", name].contains(&reference.field("object").id()) {
            continue;
        }
        let Some(&schema) = members.get(reference.field("attribute").id()) else {
            continue;
        };
        let Some(fields) = fields(schema) else {
            continue;
        };
        if attr == "input_schema" {
            fallback(m, name, run, reference, &fields, &outputs, a);
            continue;
        }
        for (key, n) in &outputs {
            if key == "error" {
                continue;
            }
            let declared = fields.get(key.as_str());
            let target = if let Some(field) = declared {
                site(m.path, field.line(), "declared output")
            } else {
                site(m.path, schema.line(), "output declaration")
            };
            let refs = vec![
                site(m.path, n.line(), "yielded output"),
                site(m.path, reference.line(), "registered output schema"),
                target,
            ];
            let names = fields.keys().copied().collect::<Vec<_>>().join(", ");
            compare(
                a,
                "block-output-name",
                &format!("{name}/{key}"),
                declared.is_some(),
                format!(
                    "{name}.run yields '{}'. Its registered {} declares {names}. Check the output name and any runtime field mapping.",
                    key,
                    schema.name()
                ),
                refs,
                None,
            );
        }
    }
}
pub(super) fn check(m: &Module, a: &mut Audit) {
    if m.source.contains("BlockSchema") && m.source.contains("yield") {
        for cls in m.tree.children().filter(|&n| base(n, "Block")) {
            block(m, cls, a);
        }
    }
    if m.source.contains("JSONSchema") && m.source.contains("command") {
        for f in m
            .tree
            .walk()
            .filter(|n| n.is("function_definition") && n.decorated())
        {
            command(m, f, a);
        }
    }
}
#[test]
fn alias_prevents_comparison() {
    let src = "class Out(BlockSchema):\n    key: str = SchemaField(alias='x')";
    let tree = parse(Path::new("block.py"), src).unwrap();
    assert!(fields(N::new(tree.root_node(), src).at(0)).is_none());
}
