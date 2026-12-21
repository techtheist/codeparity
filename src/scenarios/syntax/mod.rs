//! Syntax-backed scenarios share parsed files and emit only bounded, local comparisons.
use super::*;
use std::collections::{HashMap, HashSet};

mod comments;
mod coverage;
pub use coverage::entries;
mod cli;
mod diagnostics;
pub mod doc_params;
mod health;
mod references;
mod sdk;
pub use health::health;

/// Keep the source paired with a tree-sitter node, including cross-module lookups.
#[derive(Clone, Copy)]
struct N<'a>(Node<'a>, &'a str);
impl<'a> N<'a> {
    fn kind(self) -> &'static str {
        self.0.kind()
    }
    fn s(self) -> &'a str {
        text(self.0, self.1)
    }
    fn row(self) -> usize {
        row(self.0)
    }
    fn end(self) -> usize {
        let p = self.0.end_position();
        self.row().max(p.row + usize::from(p.column > 0))
    }
    fn f(self, k: &str) -> Option<Self> {
        self.0.child_by_field_name(k).map(|n| Self(n, self.1))
    }
    fn field(self, k: &str) -> &'a str {
        self.f(k).map_or("", Self::s)
    }
    fn parent(self) -> Option<Self> {
        self.0.parent().map(|n| Self(n, self.1))
    }
    fn parents(self) -> impl Iterator<Item = Self> {
        std::iter::successors(self.parent(), |n| n.parent())
    }
    fn prev(self) -> Option<Self> {
        self.0.prev_named_sibling().map(|n| Self(n, self.1))
    }
    fn next(self) -> Option<Self> {
        self.0.next_named_sibling().map(|n| Self(n, self.1))
    }
    fn children(self) -> Vec<Self> {
        self.0
            .named_children(&mut self.0.walk())
            .map(|n| Self(n, self.1))
            .collect()
    }
    fn all(self) -> Vec<Self> {
        self.0
            .children(&mut self.0.walk())
            .map(|n| Self(n, self.1))
            .collect()
    }
    fn code(self) -> impl Iterator<Item = Self> {
        self.children()
            .into_iter()
            .filter(|n| n.kind() != "comment")
    }
    fn walk(self) -> impl Iterator<Item = Self> {
        nodes(self.0).into_iter().map(move |n| Self(n, self.1))
    }
    fn symbol(self) -> Option<Self> {
        self.f("name")
            .or_else(|| self.f("pattern"))
            .or_else(|| self.f("left"))
    }
    fn attrs(self) -> Vec<Self> {
        let mut out = vec![];
        let mut n = self.prev();
        while let Some(item) = n.filter(|c| {
            matches!(
                c.kind(),
                "attribute_item" | "line_comment" | "block_comment"
            )
        }) {
            out.push(item);
            n = item.prev();
        }
        out.reverse();
        out
    }
    fn annotations(self) -> String {
        self.attrs()
            .into_iter()
            .filter(|n| n.kind() == "attribute_item")
            .map(Self::s)
            .collect()
    }
}

use super::repository::{historical, prose, reference_section};
fn ext(p: &Path) -> &str {
    p.extension().and_then(|x| x.to_str()).unwrap_or("")
}
fn folder(p: &Path) -> &Path {
    p.parent().unwrap_or(Path::new(""))
}
fn compare(a: &mut Audit, rule: &str, subject: &str, refs: Vec<Value>, problem: Option<String>) {
    a.count(rule);
    if let Some(message) = problem {
        a.finding(rule, subject, message, refs, "review", None, None);
    } else {
        a.links
            .push(json!({"rule":rule,"subject":subject,"evidence":refs}));
    }
}
fn roots(repo: &Repo) -> impl Iterator<Item = (&Path, N<'_>)> {
    repo.files
        .iter()
        .filter_map(|(path, src)| Some((path.as_path(), N(repo.tree(path)?, src))))
}
pub fn check(repo: &Repo, a: &mut Audit) {
    coverage::python(repo, a);
    let mut index = references::Index::default();
    for (path, root) in roots(repo) {
        let partial = root.0.has_error();
        if ext(path) == "go" {
            if !partial && path.to_string_lossy().ends_with("_test.go") {
                diagnostics::go(path, root, a);
            }
            continue;
        }
        let links = if partial {
            vec![]
        } else {
            comments::analyze(a, path, root)
        };
        match ext(path) {
            "rs" => index.rust(path, root, links),
            "java" if !partial && root.1.contains("org.springframework.web.bind.annotation") => {
                diagnostics::spring(path, root, a);
            }
            "js" | "mjs" | "ts" if !partial && root.1.contains("@tauri-apps/api/core") => {
                index.invocations(path, root, a);
            }
            _ => {}
        }
    }
    sdk::check(repo, a);
    cli::check(repo, a);
    index.finish(a);
}

#[cfg(test)]
fn fixture(files: &[(&str, &str)]) -> Audit {
    let root = tempfile::tempdir().unwrap();
    for (path, src) in files {
        let file = root.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, src).unwrap();
    }
    let mut audit = Audit::default();
    let repo = Repo::discover(root.path(), true, &mut audit);
    check(&repo, &mut audit);
    health(&repo, &mut audit, &[]);
    assert!(audit.errors.is_empty(), "{:?}", audit.errors);
    audit
}
