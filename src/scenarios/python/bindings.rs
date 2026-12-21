//! Resolve only unique explicit Python imports. Count potential local stores
//! before crediting a name, and stop at nested lexical scopes.
use super::*;

pub type Aliases = Map<String, (PathBuf, Option<String>, usize)>;

pub(super) fn aliases(stmt: N<'_>) -> Vec<(&str, &str)> {
    let from = stmt.field("module_name").node;
    stmt.children()
        .filter(|n| n.node != from)
        .map(|n| {
            if n.is("aliased_import") {
                (n.name(), n.field("alias").text())
            } else {
                (n.text(), n.text())
            }
        })
        .collect()
}
fn targets<'a>(node: N<'a>, out: &mut Vec<&'a str>) {
    let mut pending = vec![node];
    while let Some(n) = pending.pop() {
        match n.kind() {
            "identifier" => out.push(n.id()),
            "tuple" | "list" | "tuple_pattern" | "list_pattern" | "pattern_list"
            | "list_splat_pattern" | "as_pattern_target" | "expression_list" => {
                pending.extend(n.children());
            }
            _ => {}
        }
    }
}
fn count<'a>(iter: impl Iterator<Item = N<'a>>) -> Map<String, usize> {
    let mut result = Map::new();
    for n in iter {
        let mut names = vec![];
        match n.kind() {
            "decorated_definition" => continue,
            "class_definition" | "function_definition" => names.push(n.name()),
            "import_from_statement" | "import_statement" => names.extend(
                aliases(n)
                    .into_iter()
                    .map(|(_, name)| name.split('.').next().unwrap()),
            ),
            "parameters" | "lambda_parameters" => {
                for p in n.children() {
                    if !p.name().is_empty() {
                        names.push(p.name());
                    } else if p.is("typed_parameter") {
                        targets(p.at(0), &mut names);
                    } else {
                        targets(p, &mut names);
                    }
                }
            }
            "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
                targets(n.field("left"), &mut names);
            }
            "named_expression" => targets(n.field("name"), &mut names),
            "as_pattern" => targets(n.field("alias"), &mut names),
            "delete_statement" => targets(n.at(0), &mut names),
            "case_pattern" if n.at(0).is("dotted_name") => targets(n.at(0).at(0), &mut names),
            "splat_pattern" => targets(n.at(0), &mut names),
            _ => continue,
        }
        for name in names {
            *result.entry(name.into()).or_default() += 1;
        }
    }
    result
}
pub(super) fn all_names(tree: N) -> Map<String, usize> {
    count(tree.walk())
}
pub fn bound_names(scope: Node<'_>, source: &str) -> Map<String, usize> {
    let n = N::new(scope, source);
    let block = if n.body().some() { n.body() } else { n };
    count(
        block
            .scope()
            .map(N::definition)
            .chain(n.field("parameters").walk()),
    )
}
pub fn imports(repo: &Repo, path: &Path, source: &str, scope: Node<'_>) -> Aliases {
    let mut resolved = Map::new();
    let names = bound_names(scope, source);
    if names.contains_key("*") {
        return resolved;
    }
    let n = N::new(scope, source);
    let block = if n.body().some() { n.body() } else { n };
    for stmt in block
        .children()
        .filter(|n| matches!(n.kind(), "import_statement" | "import_from_statement"))
    {
        let module = stmt.field("module_name").text();
        let level = module.len() - module.trim_start_matches('.').len();
        let roots = if level > 0 {
            if level >= path.components().count() {
                continue;
            }
            vec![path.ancestors().nth(level).unwrap()]
        } else {
            vec![
                Path::new(""),
                Path::new("src"),
                path.parent().unwrap_or(Path::new("")),
            ]
        };
        for (sym, key) in aliases(stmt) {
            if names.get(key.split('.').next().unwrap()) != Some(&1) {
                continue;
            }
            let member = stmt.is("import_from_statement").then_some(sym);
            let rel = if member.is_some() {
                module.trim_start_matches('.')
            } else {
                sym
            }
            .replace('.', "/");
            let mut candidates = Set::new();
            for root in &roots {
                let base = root.join(&rel);
                let file = base.with_extension("py");
                if !rel.is_empty() && repo.files.contains_key(&file) {
                    candidates.insert((file, member));
                }
                let mut children = false;
                if let Some(name) = member {
                    for child in [
                        base.join(format!("{name}.py")),
                        base.join(name).join("__init__.py"),
                    ] {
                        if repo.files.contains_key(&child) {
                            candidates.insert((child, None));
                            children = true;
                        }
                    }
                }
                let init = base.join("__init__.py");
                if let Some(src) = repo.files.get(&init)
                    && (!children
                        || src.contains(sym)
                        || src.contains('*')
                        || src.contains("__getattr__"))
                {
                    candidates.insert((init, member));
                }
            }
            if candidates.len() == 1 {
                let (dest, member) = candidates.pop_first().unwrap();
                resolved.insert(key.into(), (dest, member.map(str::to_owned), stmt.line()));
            }
        }
    }
    resolved
}
pub fn imported(aliases: &Aliases, target: &str) -> Option<(PathBuf, String)> {
    let mut prefix = target;
    while !prefix.is_empty() {
        if let Some((path, member, _)) = aliases.get(prefix) {
            let suffix = target[prefix.len()..].trim_start_matches('.');
            let qualified = [member.as_deref().unwrap_or(""), suffix]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(".");
            return Some((path.clone(), qualified));
        }
        prefix = prefix.rsplit_once('.')?.0;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_rebinding_is_local() {
        let s = "import lib\ndef other(lib): pass\n";
        let t = parse(Path::new("m.py"), s).unwrap();
        assert_eq!(bound_names(t.root_node(), s)["lib"], 1);
        assert_eq!(all_names(N::new(t.root_node(), s))["lib"], 2);
    }
}
