//! Repository scenarios resolve only local, literal evidence. They never execute example commands.
use super::*;
use std::collections::{HashMap, HashSet};
mod markdown;
use markdown::fence;
pub use markdown::{contents, reference_section};
pub use markdown::{historical, prose};
mod citations;
pub use citations::{citations, unfenced};
mod agents;
mod defaults;
mod environment;
mod history;
mod ownership;
mod references;
mod runtime;
mod rust_defaults;
mod tasks;

pub fn check(repo: &Repo, a: &mut Audit) {
    citations::check(repo, a);
    tasks::check(repo, a);
    agents::check(repo, a);
    runtime::check(repo, a);
    references::check(repo, a);
    defaults::check(repo, a);
    ownership::check(repo, a);
    environment::check(repo, a);
    if a.errors.is_empty() && repo.old.is_some() {
        history::check(repo, a);
    }
}
fn numbered(src: &str) -> impl Iterator<Item = (usize, &str)> {
    src.lines().enumerate().map(|(i, s)| (i + 1, s))
}
fn docs(repo: &Repo) -> impl Iterator<Item = (&Path, &str)> {
    repo.files
        .iter()
        .filter(|(p, _)| ext(p) == "md")
        .map(|(p, s)| (p.as_path(), s.as_str()))
}
fn sources(repo: &Repo) -> impl Iterator<Item = (&Path, &str, Node<'_>)> {
    repo.trees
        .iter()
        .filter(|(_, t)| !t.root_node().has_error())
        .map(|(p, t)| (p.as_path(), repo.files[p].as_str(), t.root_node()))
}
fn name(p: &Path) -> &str {
    p.file_name().and_then(|s| s.to_str()).unwrap_or("")
}
fn stem(p: &Path) -> &str {
    p.file_stem().and_then(|s| s.to_str()).unwrap_or("")
}
fn ext(p: &Path) -> &str {
    p.extension().and_then(|s| s.to_str()).unwrap_or("")
}
fn parent(p: &Path) -> &Path {
    p.parent().unwrap_or(Path::new(""))
}
fn path_str(p: &Path) -> &str {
    p.to_str().filter(|s| !s.is_empty()).unwrap_or(".")
}
fn scope(p: &Path) -> Option<&Path> {
    Some(if p.as_os_str().is_empty() {
        Path::new(".")
    } else {
        p
    })
}
fn instruction(p: &Path) -> bool {
    matches!(
        name(p),
        "AGENTS.md" | "CLAUDE.md" | "GEMINI.md" | "copilot-instructions.md"
    )
}
fn base(p: &Path) -> &Path {
    if p == Path::new(".github/copilot-instructions.md") {
        Path::new("")
    } else {
        parent(p)
    }
}
fn normalize(dir: &Path, raw: &str) -> Option<PathBuf> {
    let mut out = dir.to_owned();
    for part in Path::new(raw).components() {
        match part {
            std::path::Component::CurDir => (),
            std::path::Component::ParentDir if out.pop() => (),
            std::path::Component::Normal(p) => out.push(p),
            _ => return None,
        }
    }
    Some(out)
}
pub(crate) fn state(repo: &Repo, path: &Path) -> Option<bool> {
    let mut p = repo.root.clone();
    if path.is_absolute() {
        return None;
    }
    for part in path {
        if part.to_str()?.starts_with('.') {
            return None;
        }
        p.push(part);
        let relative = p.strip_prefix(&repo.root).ok()?;
        if !repo.in_scope(relative) && !repo.directory_in_scope(relative) {
            return Some(false);
        }
        match std::fs::symlink_metadata(&p) {
            Ok(m) if !m.is_symlink() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
            _ => return None,
        }
    }
    Some(true)
}
fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|n| n.kind() != "comment")
        .collect()
}
fn field<'a>(n: Node<'a>, key: &str) -> Option<Node<'a>> {
    n.child_by_field_name(key)
}
fn value<'s>(n: Node<'_>, key: &str, s: &'s str) -> &'s str {
    field(n, key).map(|k| text(k, s)).unwrap_or("")
}
fn link(a: &mut Audit, rule: &str, subject: &str, refs: Vec<Value>) {
    a.links
        .push(json!({"rule":rule,"subject":subject,"evidence":refs}));
}
fn review(
    a: &mut Audit,
    rule: &str,
    subject: &str,
    msg: String,
    refs: Vec<Value>,
    owner: Option<&Path>,
) {
    a.finding(rule, subject, msg, refs, "review", owner, None);
}
fn changed(repo: &Repo, path: &Path) -> bool {
    repo.scope["paths"]
        .as_array()
        .is_some_and(|xs| xs.iter().any(|x| *x == path_str(path)))
}
fn old_path<'a>(repo: &'a Repo, path: &'a Path) -> &'a Path {
    repo.scope["previous_paths"][path_str(path)]
        .as_str()
        .map(Path::new)
        .unwrap_or(path)
}
fn before(repo: &Repo, path: &Path) -> Option<String> {
    let p = repo.old.as_ref()?.join(old_path(repo, path));
    let m = p.symlink_metadata().ok()?;
    if !m.is_file() || m.len() > 4 * 1024 * 1024 {
        return None;
    }
    Some(
        std::fs::read_to_string(p)
            .ok()?
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n"),
    )
}
