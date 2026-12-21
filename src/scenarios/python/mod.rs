//! Python contracts share an immutable syntax index. Unsupported expressions
//! and ambiguous bindings have no result. Target code is never imported.
use super::*;
pub(crate) mod syntax;
use syntax::*;
mod bindings;
pub use bindings::{bound_names, imported, imports};
mod behavior;
mod cases;
mod cli;
mod digest;
mod docs;
mod grammar;
pub use grammar::syntax_error;
mod models;
mod overlays;
mod routes;
mod schema;

type Map<K, V> = BTreeMap<K, V>;
type Set<K> = BTreeSet<K>;

fn compare(
    a: &mut Audit,
    rule: &str,
    subject: &str,
    ok: bool,
    message: String,
    refs: Vec<Value>,
    scope: Option<&Path>,
) {
    a.count(rule);
    if ok {
        a.links
            .push(json!({"rule":rule,"subject":subject,"evidence":refs}));
    } else {
        a.finding(rule, subject, message, refs, "review", scope, None);
    }
}

struct Module<'a> {
    path: &'a Path,
    source: &'a str,
    tree: N<'a>,
    lines: Vec<&'a str>,
    names: Map<String, usize>,
    test: bool,
    helpers: Map<&'a str, N<'a>>,
}
impl<'a> Module<'a> {
    fn new(path: &'a Path, source: &'a str, node: Node<'a>) -> Self {
        let tree = N::new(node, source);
        let names = bindings::all_names(tree);
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let test = file.starts_with("test_") || file.ends_with("_test.py");
        let mut helpers = Map::new();
        if !test && !names.contains_key("*") {
            for f in tree
                .children()
                .filter(|f| f.sync() && names.get(f.name()) == Some(&1))
            {
                let p = f.field("parameters");
                if p.children().count() <= 6
                    && !p.walk().any(|n| {
                        matches!(
                            n.kind(),
                            "list_splat_pattern"
                                | "dictionary_splat_pattern"
                                | "keyword_separator"
                                | "positional_separator"
                        )
                    })
                    && f.end() - f.line() <= 60
                {
                    helpers.insert(f.name(), f);
                }
            }
        }
        Self {
            path,
            source,
            tree,
            lines: source.split('\n').collect(),
            names,
            test,
            helpers,
        }
    }
    fn functions(&self) -> impl Iterator<Item = N<'a>> {
        self.tree.children().map(N::definition).filter(|f| f.sync())
    }
    fn imported(&self, module: &str) -> bool {
        self.names.get(module) == Some(&1)
            && self.tree.children().any(|stmt| {
                stmt.is("import_statement") && stmt.children().any(|n| n.text() == module)
            })
    }
}
pub fn check(repo: &Repo, a: &mut Audit) {
    let mut modules = Map::new();
    for (path, src) in &repo.files {
        if path.extension().is_none_or(|e| e != "py") {
            continue;
        }
        let Some(node) = repo.tree(path) else {
            continue;
        };
        if node.has_error()
            || a.errors
                .iter()
                .any(|err| err["path"].as_str() == path.to_str())
        {
            continue;
        }
        let m = Module::new(path, src, node);
        docs::check(&m, a);
        digest::check(&m, a);
        schema::check(&m, a);
        behavior::check(&m, a);
        modules.insert(path.as_path(), m);
    }
    models::check(repo, &modules, a);
    routes::check(repo, &modules, a);
    cases::check(repo, &modules, a);
    cli::check(repo, &modules, a);
    overlays::check(repo, &modules, a);
}
pub use cases::{outcome, traces};
