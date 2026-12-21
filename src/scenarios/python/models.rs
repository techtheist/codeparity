//! Compare sibling Pydantic model declarations with documented defaults
//! and accepted Literal values. Require one owner and a single scalar type.
use super::super::repository::prose;
use super::*;
use Scalar::*;
struct Field {
    kind: Scalar,
    choices: Vec<Scalar>,
    default: Option<Scalar>,
    line: usize,
}
/// Recognize simple annotations, Literal choices and unambiguous Field defaults.
fn schema(n: N, names: &Map<&str, &str>) -> Option<Field> {
    let ty = n.field("type");
    let mut choices = vec![];
    let kind = match ty.text() {
        "int" => Int(0),
        "str" => Str(String::new()),
        "bool" => Bool(false),
        _ if names.get(ty.at(0).at(0).id()) == Some(&"Literal") => {
            choices = ty
                .at(0)
                .at(1)
                .children()
                .map(|p| Scalar::parse(if p.is("type") { p.at(0) } else { p }))
                .collect::<Option<_>>()?;
            let first = choices.first()?;
            if first == &Null || choices.iter().any(|v| !v.same(first)) {
                return None;
            }
            first.clone()
        }
        _ => return None,
    };
    let mut val = n.field("right");
    if names.get(val.func().id()) == Some(&"Field") {
        if val
            .keywords()
            .any(|k| !matches!(k.name(), "default" | "description" | "title"))
        {
            return None;
        }
        let supplied = val
            .args()
            .into_iter()
            .chain(
                val.keywords()
                    .filter(|kw| kw.name() == "default")
                    .map(|kw| kw.field("value")),
            )
            .collect::<Vec<_>>();
        if supplied.len() != 1 {
            return None;
        }
        val = supplied[0];
    }
    let default = if val.some() {
        let value = Scalar::parse(val)?;
        if !value.same(&kind) || !choices.is_empty() && !choices.contains(&value) {
            return None;
        }
        Some(value)
    } else {
        None
    };
    Some(Field {
        kind,
        choices,
        default,
        line: val.line(),
    })
}
/// Read explicit defaults and accepted choices from local prose and tables.
fn claims(text: &str) -> Vec<(usize, &str, bool, &str)> {
    let mut header = vec![];
    let mut out = vec![];
    for (line, raw) in prose(text) {
        let s = raw.trim();
        if !s.starts_with('|') {
            header.clear();
            if let Some(c) = re!(r"^(?:[-*] )?\x60((?:[A-Z]\w*\.)?[a-z][a-z0-9_]{0,99})\x60 (defaults to|has a default of|accepts) (\x60?[\w.-]+?\x60?)\.?$").captures(s) {
                out.push((line, c.get(1).unwrap().as_str(), &c[2] == "accepts", c.get(3).unwrap().as_str().trim_matches('\x60')));
            }
            continue;
        }
        let cells = s
            .trim_matches('|')
            .split('|')
            .map(|s| s.trim().trim_matches('\x60'))
            .collect::<Vec<_>>();
        let name = cells[0];
        if matches!(
            name.to_lowercase().as_str(),
            "field" | "setting" | "parameter" | "key"
        ) {
            header = cells.iter().map(|s| s.to_lowercase()).collect();
        } else if header.len() == cells.len()
            && re!(r"^(?:[A-Z]\w*\.)?[a-z][a-z0-9_]{0,99}$").is_match(name)
            && !re!(r"(?i)\b(if|when|unless|only|except|overrides?|depending)\b").is_match(raw)
        {
            for (column, v) in header.iter().zip(cells).skip(1) {
                match column.as_str() {
                    "default" | "default value" => out.push((line, name, false, v)),
                    "choices" | "allowed values" | "valid values" => out.extend(
                        v.split(',')
                            .map(|s| (line, name, true, s.trim().trim_matches('\x60'))),
                    ),
                    _ => {}
                }
            }
        }
    }
    out
}
pub(super) fn check(repo: &Repo, modules: &Map<&Path, Module>, a: &mut Audit) {
    let mut fields: Map<_, Vec<_>> = Map::new();
    for m in modules.values().filter(|m| {
        !m.test
            && m.source.contains("pydantic")
            && !m.names.contains_key("*")
            && !m
                .path
                .iter()
                .any(|s| matches!(s.to_str(), Some("test" | "tests" | "examples" | "fixtures")))
    }) {
        let mut names = Map::new();
        for stmt in m.tree.children().filter(|n| n.is("import_from_statement")) {
            for (sym, key) in bindings::aliases(stmt) {
                if m.names.get(key) == Some(&1)
                    && matches!(
                        (stmt.field("module_name").text(), sym),
                        ("pydantic", "BaseModel" | "BaseSettings" | "Field")
                            | ("pydantic_settings", "BaseSettings")
                            | ("typing", "Literal")
                    )
                {
                    names.insert(key, sym);
                }
            }
        }
        for cls in m.tree.children().filter(|n| n.is("class_definition")) {
            let bases = cls.field("superclasses");
            if bases.children().count() != 1
                || !matches!(
                    names.get(bases.at(0).id()),
                    Some(&"BaseModel" | &"BaseSettings")
                )
            {
                continue;
            }
            for n in cls.body().children().filter(|n| {
                n.is("assignment") && n.field("type").some() && n.field("left").is("identifier")
            }) {
                let name = n.field("left").id();
                for key in [name.to_string(), format!("{}.{name}", cls.name())] {
                    fields.entry((m.path.parent(), key)).or_default().push((
                        m.path,
                        n.line(),
                        schema(n, &names),
                    ));
                }
            }
        }
    }
    if fields.is_empty() {
        return;
    }
    for (doc, src) in repo
        .files
        .iter()
        .filter(|(p, _)| p.extension().is_some_and(|e| e == "md"))
    {
        for (line, key, choice, raw) in claims(src) {
            if raw.len() > 80
                || !re!(r"^[\w-]+(?:\.[\w-]+)*$").is_match(raw)
                || matches!(
                    raw.to_lowercase().as_str(),
                    "none" | "null" | "-" | "required" | "mandatory" | "varies"
                )
            {
                continue;
            }
            let Some([(path, row, Some(field))]) = fields
                .get(&(doc.parent(), key.to_string()))
                .map(Vec::as_slice)
            else {
                continue;
            };
            let value = match field.kind {
                Int(_) if re!(r"^-?[0-9]{1,18}$").is_match(raw) => Int(raw.parse().unwrap()),
                Bool(_)
                    if raw.eq_ignore_ascii_case("true") || raw.eq_ignore_ascii_case("false") =>
                {
                    Bool(raw.eq_ignore_ascii_case("true"))
                }
                Str(_) => Str(raw.into()),
                _ => continue,
            };
            let (rule, subject, ok, reference, message) = if choice && !field.choices.is_empty() {
                (
                    "python-field-choice",
                    format!("{key}/{raw}"),
                    field.choices.contains(&value),
                    site(path, *row, "Literal options"),
                    format!(
                        "The guide lists {raw} for {key}, outside the declared Literal choices."
                    ),
                )
            } else if !choice && let Some(default) = &field.default {
                let message = if matches!(value, Str(_)) {
                    format!(
                        "The documented default for {key} differs from the declared model default."
                    )
                } else {
                    format!(
                        "The guide gives {key} a default of {raw}. The model declares {}.",
                        default.repr()
                    )
                };
                (
                    "python-field-default",
                    key.to_string(),
                    &value == default,
                    site(path, field.line, "declared default"),
                    message,
                )
            } else {
                continue;
            };
            compare(
                a,
                rule,
                &subject,
                ok,
                message + " Verify the model and deployment scope.",
                vec![site(doc, line, "documentation"), reference],
                None,
            );
        }
    }
}
#[test]
fn explicit_table() {
    assert_eq!(
        claims("| Field | Choices |\n| mode | a,b |"),
        [(2, "mode", true, "a"), (2, "mode", true, "b")]
    );
}
