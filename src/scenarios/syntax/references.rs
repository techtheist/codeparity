//! Resolve Rustdoc links and qualified members within a source tree. Check Tauri
//! invocations only when both registration and command signature are unique.
use super::*;
type Keys = BTreeSet<String>;
type Reference = (String, Value, Value);
#[derive(Default)]
struct Scope<'a> {
    partial: bool,
    words: HashSet<&'a str>,
    owners: HashMap<&'a str, Vec<Value>>,
    functions: HashMap<&'a str, Vec<Value>>,
    calls: HashMap<&'a str, Vec<Value>>,
    comments: Vec<(&'a str, &'a str, Value)>,
    links: Vec<Reference>,
}
#[derive(Default)]
pub(super) struct Index<'a> {
    scopes: BTreeMap<&'a Path, Scope<'a>>,
    signatures: HashMap<&'a str, Vec<(Keys, Value)>>,
    registry: HashMap<&'a str, Vec<Value>>,
    invocations: Vec<(&'a str, Keys, Value)>,
}
fn command_args(node: N) -> Option<Keys> {
    if !node.attrs().iter().any(|a| a.s() == "#[tauri::command]") {
        return None;
    }
    let mut out = Keys::new();
    for arg in node.f("parameters")?.children() {
        let key = arg.field("pattern");
        if !re!(r"^[a-z]\w*$").is_match(key) {
            return None;
        }
        if !re!(r"^(?:tauri::)?(?:State|AppHandle|Window|WebviewWindow|Webview|Option)\b")
            .is_match(arg.field("type"))
        {
            out.insert(
                re!(r"_([a-z])")
                    .replace_all(key, |m: &regex::Captures| m[1].to_uppercase())
                    .into_owned(),
            );
        }
    }
    Some(out)
}
fn invocation(node: N<'_>) -> Option<(&str, Keys)> {
    let args = node.f("arguments")?.children();
    if !(1..=2).contains(&args.len()) || args[0].kind() != "string" {
        return None;
    }
    let name = args[0].s().trim_matches(['\'', '"']);
    if !re!(r"^[a-z]\w*$").is_match(name) {
        return None;
    }
    let mut keys = Keys::new();
    if let Some(obj) = args.get(1) {
        if obj.kind() != "object" {
            return None;
        }
        for entry in obj.children() {
            let key = match entry.kind() {
                "pair" => entry.field("key").trim_matches(['\'', '"']),
                "shorthand_property_identifier" => entry.s(),
                _ => return None,
            };
            if !re!(r"^\w+$").is_match(key) {
                return None;
            }
            keys.insert(key.into());
        }
    }
    Some((name, keys))
}
fn module_links(path: &Path, scope: &Path, root: N) -> Vec<Reference> {
    let mut links = vec![];
    if !scope.ends_with("src") {
        return links;
    }
    let mut file = path.strip_prefix(scope).unwrap().with_extension("");
    if matches!(
        file.file_name().and_then(|s| s.to_str()),
        Some("mod" | "lib" | "main")
    ) {
        file.pop();
    }
    let module = std::iter::once("crate")
        .chain(file.iter().filter_map(|s| s.to_str()))
        .collect::<Vec<_>>()
        .join("::");
    let exports = root
        .code()
        .filter(|s| s.kind() == "use_declaration" && s.s().starts_with("pub use "))
        .collect::<Vec<_>>();
    if exports.is_empty() || exports.iter().any(|s| s.s().contains('*')) {
        return links;
    }
    for n in root
        .code()
        .filter(|n| n.kind() == "line_comment" && n.s().starts_with("//!"))
    {
        for m in
            re!(r"\]\(((?:crate(?:::\w+)*|self))::([a-z]\w*_\w+)(?:\(\))?\)").captures_iter(n.s())
        {
            if &m[1] != "self" && m[1] != module {
                continue;
            }
            let name = &m[2];
            let first = name.split('_').next().unwrap();
            let last = name.rsplit('_').next().unwrap();
            let mut matches = exports.iter().filter(|e| {
                re!(r"\w+").find_iter(e.s()).any(|word| {
                    let s = word.as_str();
                    s.starts_with(&format!("{first}_"))
                        && s.ends_with(&format!("_{last}"))
                        && s.len() >= first.len() + 1 + last.len()
                })
            });
            if let Some(target) = matches.next()
                && matches.next().is_none()
            {
                links.push((
                    name.into(),
                    site(path, n.row(), "module Rustdoc link"),
                    site(path, target.row(), "related public re-export"),
                ));
            }
        }
    }
    links
}
impl<'a> Index<'a> {
    pub(super) fn rust(&mut self, path: &'a Path, root: N<'a>, mut links: Vec<Reference>) {
        let folder = path
            .ancestors()
            .skip(1)
            .find(|p| p.ends_with("src"))
            .unwrap_or(folder(path));
        let scope = self.scopes.entry(folder).or_default();
        let partial = root.0.has_error();
        if !partial {
            links.extend(module_links(path, folder, root));
        }
        scope.links.extend(links);
        scope.partial |= partial;
        for n in root.walk() {
            match n.kind() {
                "type_identifier" | "identifier" | "field_identifier" => {
                    scope.words.insert(n.s());
                }
                "call_expression" => {
                    if let Some(callee) = n
                        .f("function")
                        .filter(|f| f.kind() == "scoped_identifier")
                        .and_then(|f| f.f("name"))
                    {
                        scope.calls.entry(callee.s()).or_default().push(site(
                            path,
                            callee.row(),
                            "possible replacement call",
                        ));
                    }
                }
                "struct_item" | "enum_item" | "trait_item" => {
                    if let Some(name) = n.f("name") {
                        scope.owners.entry(name.s()).or_default().push(site(
                            path,
                            name.row(),
                            "type declaration",
                        ));
                    }
                }
                "line_comment" => {
                    for m in re!(r"`((?:\w+::)*)([A-Z]\w*)::(\w+)(?:\(\))?`").captures_iter(n.s()) {
                        let [prefix, owner, member] = m.extract().1;
                        if prefix.is_empty()
                            || ["crate::", "self::", "super::"]
                                .iter()
                                .any(|s| prefix.starts_with(s))
                        {
                            scope
                                .comments
                                .push((owner, member, site(path, n.row(), "comment")));
                        }
                    }
                }
                "function_item" => {
                    if let Some(name) = n.f("name") {
                        scope.functions.entry(name.s()).or_default().push(site(
                            path,
                            name.row(),
                            "possible renamed function",
                        ));
                        if !partial && let Some(keys) = command_args(n) {
                            self.signatures
                                .entry(name.s())
                                .or_default()
                                .push((keys, site(path, name.row(), "command signature")));
                        }
                    }
                }
                "macro_invocation" if n.field("macro") == "tauri::generate_handler" => {
                    if let Some(group) = n.children().last().filter(|g| g.kind() == "token_tree") {
                        for arg in group
                            .s()
                            .trim_matches(['[', ']', '(', ')', '{', '}'])
                            .split(',')
                        {
                            self.registry
                                .entry(arg.trim().rsplit("::").next().unwrap())
                                .or_default()
                                .push(site(path, n.row(), "registration"));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    pub(super) fn invocations(&mut self, path: &Path, root: N<'a>, a: &mut Audit) {
        for call in root.walk().filter(|n| n.kind() == "call_expression") {
            let Some(f) = call.f("function") else {
                continue;
            };
            if f.s() != "invoke"
                && !(ext(path) == "ts"
                    && f.kind() == "await_expression"
                    && f.code().next().is_some_and(|n| n.s() == "invoke"))
            {
                continue;
            }
            if let Some((name, keys)) = invocation(call) {
                self.invocations
                    .push((name, keys, site(path, f.row(), "invoke")));
            } else {
                a.skip("dynamic_invocation");
            }
        }
    }
    pub(super) fn finish(self, a: &mut Audit) {
        for (folder, scope) in self.scopes {
            if scope.partial {
                continue;
            }
            let display = if folder.as_os_str().is_empty() {
                "."
            } else {
                folder.to_str().unwrap_or_default()
            };
            for (name, link, related) in scope.links {
                a.count("rust-doc-link");
                if scope.words.contains(name.as_str()) {
                    continue;
                }
                a.finding("rust-doc-link",&name,format!("Rustdoc links to {name}. No matching identifier was found in {display}. Check for a rename, generated item or external link definition."),vec![link,related],"review",Some(Path::new(display)),None);
            }
            for (owner, member, comment) in scope.comments {
                let Some(owners) = scope.owners.get(owner) else {
                    continue;
                };
                let local: Vec<_> = owners
                    .iter()
                    .filter(|o| o["path"] == comment["path"])
                    .collect();
                let Some(decl) = (match local.as_slice() {
                    [decl] => Some(*decl),
                    [] if owners.len() == 1 => owners.first(),
                    _ => None,
                }) else {
                    continue;
                };
                a.count("rust-member");
                if scope.words.contains(member) {
                    continue;
                }
                let subject = format!("{owner}::{member}");
                let mut message = format!(
                    "Comment references {subject}. No {member} identifier found in {display} Rust syntax."
                );
                let snake = re!(r"([a-z0-9])([A-Z])")
                    .replace_all(member, "${1}_${2}")
                    .to_lowercase();
                let mut refs = vec![comment, decl.clone()];
                if let Some([alternative]) = scope.functions.get(snake.as_str()).map(Vec::as_slice)
                {
                    refs.push(alternative.clone());
                    if let Some(call) = scope
                        .calls
                        .get(snake.as_str())
                        .into_iter()
                        .flatten()
                        .filter(|c| c["path"] == refs[0]["path"])
                        .min_by_key(|c| {
                            c["line"]
                                .as_u64()
                                .unwrap()
                                .abs_diff(refs[0]["line"].as_u64().unwrap())
                        })
                    {
                        refs.push(call.clone());
                    }
                    message.push_str(&format!(
                        " Check whether {snake} is the intended reference."
                    ));
                }
                a.finding(
                    "rust-member",
                    subject,
                    message,
                    refs,
                    "review",
                    Some(Path::new(decl["path"].as_str().unwrap())),
                    None,
                );
            }
        }
        for (cmd, keys, call) in self.invocations {
            let (Some([registration]), Some([(required, signature)])) = (
                self.registry.get(cmd).map(Vec::as_slice),
                self.signatures.get(cmd).map(Vec::as_slice),
            ) else {
                a.skip("ambiguous_or_unresolved_invocation");
                continue;
            };
            let missing = required
                .difference(&keys)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let refs = vec![call, signature.clone(), registration.clone()];
            if missing.is_empty() {
                compare(a, "tauri-arguments", cmd, refs, None);
            } else {
                compare(
                    a,
                    "tauri-arguments",
                    &format!("{cmd}/{missing}"),
                    refs,
                    Some(format!(
                        "Call to {cmd} omits apparent required argument(s) {missing}."
                    )),
                );
            }
        }
    }
}

#[test]
fn tauri_requires_a_unique_registration_and_literal_keys() {
    let audit = fixture(&[
        (
            "src/lib.rs",
            "#[tauri::command]\nfn send(user_id:String,limit:Option<u64>){}\nfn setup(){tauri::generate_handler![send];}",
        ),
        (
            "src/app.ts",
            "import {invoke} from '@tauri-apps/api/core';\ninvoke('send', {});\ninvoke('send', {userId: 'a'});\ninvoke('send', {...vars});",
        ),
    ]);
    assert_eq!(audit.checks["tauri-arguments"], 2);
    assert_eq!(audit.skipped["dynamic_invocation"], 1);
    let finding = audit
        .items
        .values()
        .find(|r| r["rule"] == "tauri-arguments")
        .unwrap();
    assert_eq!(finding["subject"], "send/userId");
    assert_eq!(finding["evidence"][0]["line"], 2);
}
