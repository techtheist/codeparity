//! Inventory methods, attached documentation, calls and syntactic witnesses without executing repository code.
use super::*;
pub(super) fn build(repo: &Repo, r: &Value, code_first: bool, a: &Audit) -> Inventory {
    let mut out = Inventory {
        commands: scenarios::syntax::entries(repo),
        ..Inventory::default()
    };
    let language = r["language"].as_str().unwrap_or("auto");
    let mut files = BTreeMap::from([
        ("md", vec![]),
        ("rust", vec![]),
        ("python", vec![]),
        ("java", vec![]),
    ]);
    let classify = |p: &Path| -> Option<&'static str> {
        let kind = match p.extension()?.to_str()? {
            "md" => "md",
            "rs" => "rust",
            "py" => "python",
            "java" => "java",
            _ => return None,
        };
        if kind == "md" {
            return (p == Path::new("README.md") || p.starts_with("docs")).then_some(kind);
        }
        if language != "auto" && language != kind {
            return None;
        }
        if !code_first
            && ["eval", "scripts", "examples"]
                .iter()
                .any(|x| p.starts_with(x))
            && !out.commands.iter().any(|(_, f, _, _)| p == f)
        {
            return None;
        }
        Some(kind)
    };
    for p in repo.files.keys() {
        if let Some(k) = classify(p) {
            files
                .get_mut(k)
                .unwrap()
                .push(p.to_string_lossy().into_owned());
        }
    }
    for err in &a.errors {
        if err["error"] == "UnicodeDecodeError"
            && let Some(p) = err["path"].as_str()
            && classify(Path::new(p)) == Some("python")
        {
            files.get_mut("python").unwrap().push(p.to_owned());
            out.skipped
                .push(json!({"file":p,"reason":"UnicodeDecodeError"}));
        }
    }
    for file in &files["md"] {
        out.docs.extend(sentences(
            file,
            &repo.files[Path::new(file)],
            0,
            false,
            None,
        ));
    }
    let modules = files["python"]
        .iter()
        .filter_map(|p| Path::new(p).file_stem()?.to_str())
        .collect();
    for k in ["python", "rust", "java"] {
        for file in &files[k] {
            let p = Path::new(file);
            let Some(tree) = repo.tree(p) else { continue };
            let s = &repo.files[p];
            let root = N(tree, s);
            if k == "python" {
                if tree.has_error() {
                    out.skipped
                        .push(json!({"file":file,"reason":"SyntaxError"}));
                } else {
                    python::index(&mut out, file, root, &modules);
                }
            } else {
                index(&mut out, file, root, k == "rust");
            }
        }
    }
    out.files = files;
    out
}

pub(super) fn sentences(
    file: &str,
    src: &str,
    offset: usize,
    java: bool,
    owner: Option<usize>,
) -> Vec<Value> {
    let mut out = vec![];
    let mut fenced = false;
    let mut paragraph = String::new();
    let mut locations = vec![];
    for (i, raw) in src.lines().chain([""]).enumerate() {
        let line = i + 1 + offset;
        let fence = raw.trim().starts_with("```");
        if fence {
            fenced = !fenced;
        }
        let mut s = if fenced || fence {
            String::new()
        } else {
            raw.to_owned()
        };
        if java {
            s = re!(r"^\s*(?:/\*\*|\*)\s?|\*/\s*$")
                .replace_all(&s, "")
                .into_owned();
            s = re!(r"\{@(?:code|link) ([^}]+)\}")
                .replace_all(&s, "$1")
                .into_owned();
        }
        if (s.trim().is_empty() || re!(r"^\s*(?:#|\||[-*] |\d+\. )").is_match(&s))
            && !paragraph.is_empty()
        {
            let mut start = 0;
            for end in re!(r"[.!?](?:\s|$)")
                .find_iter(&paragraph)
                .map(|m| m.start() + 1)
                .chain([paragraph.len()])
            {
                let claim = paragraph[start..end].trim();
                if claim.chars().count() >= 12 && BEHAVIOR.is_match(claim) {
                    let mut rows = locations
                        .iter()
                        .filter_map(|&(n, a, b)| (a < end && b > start).then_some(n));
                    if let Some(first) = rows.next() {
                        let mut q = json!({"file":file,"lines":[first,rows.next_back().unwrap_or(first)],"text":claim});
                        if let Some(n) = owner {
                            q["owner_line"] = json!(n);
                        }
                        out.push(q);
                    }
                }
                start = end;
            }
            paragraph.clear();
            locations.clear();
        }
        if re!(r"^\s*\|\s*`?--[a-zA-Z]").is_match(&s) && BEHAVIOR.is_match(&s) {
            out.push(json!({"file":file,"lines":[line,line],"text":s.trim().trim_matches('|').trim().replace('`',"").replace("**",""),"kind":"option_row"}));
            continue;
        }
        if s.trim().is_empty() || s.starts_with(['#', '|']) {
            continue;
        }
        let raw = re!(r"^\s*(?:[-*] |\d+\. )")
            .replace(&s, "")
            .replace("**", "")
            .replace('`', "");
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        locations.push((line, paragraph.len(), paragraph.len() + raw.len()));
        paragraph += raw;
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct N<'a>(pub Node<'a>, pub &'a str);
impl<'a> N<'a> {
    pub fn kind(self) -> &'static str {
        self.0.kind()
    }
    pub fn s(self) -> &'a str {
        text(self.0, self.1)
    }
    pub fn line(self) -> usize {
        row(self.0)
    }
    pub fn end(self) -> usize {
        self.0.end_position().row + 1
    }
    pub fn field(self, key: &str) -> Option<Self> {
        self.0.child_by_field_name(key).map(|n| Self(n, self.1))
    }
    pub fn val(self, key: &str) -> &'a str {
        self.field(key).map_or("", Self::s)
    }
    pub fn children(self) -> Vec<Self> {
        self.0
            .named_children(&mut self.0.walk())
            .map(|n| Self(n, self.1))
            .collect()
    }
    pub fn first(self) -> Option<Self> {
        self.0.named_child(0).map(|n| Self(n, self.1))
    }
    pub fn parent(self) -> Option<Self> {
        self.0.parent().map(|n| Self(n, self.1))
    }
    pub fn all(self) -> impl Iterator<Item = Self> {
        nodes(self.0).into_iter().map(move |n| Self(n, self.1))
    }
    fn attrs(self) -> impl Iterator<Item = Self> {
        std::iter::successors(
            self.0.prev_named_sibling(),
            tree_sitter::Node::prev_named_sibling,
        )
        .take_while(|x| {
            matches!(
                x.kind(),
                "attribute_item" | "line_comment" | "block_comment"
            )
        })
        .map(move |n| Self(n, self.1))
    }
}

pub(super) fn stem(file: &str) -> &str {
    Path::new(file)
        .file_stem()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
}

fn index(out: &mut Inventory, file: &str, root: N, rust: bool) {
    let test = re!(r"(^|/)(tests?|__tests__)/|(^|/)(tests?|test_\w+)\.|[._](test|spec)\.")
        .is_match(file)
        || (!rust && (file.ends_with("Test.java") || file.ends_with("Tests.java")));
    let mut stack = vec![(root, test)];
    while let Some((n, mut test)) = stack.pop() {
        if !rust && !test && n.kind() == "block_comment" && n.s().starts_with("/**") {
            let owner =
                n.0.next_named_sibling()
                    .filter(|x| x.kind() == "method_declaration" && !x.has_error())
                    .map(row);
            out.docs
                .extend(sentences(file, n.s(), n.line() - 1, true, owner));
        }
        let mut marked = false;
        let mut ignored = false;
        let mut line = n.line();
        if rust && matches!(n.kind(), "function_item" | "mod_item") {
            // Rustdoc and attributes belong to the declaration in the original grammar.
            for attr in n.attrs() {
                if attr.kind() != "attribute_item" {
                    if attr.s().starts_with("///") || attr.s().starts_with("/**") {
                        line = attr.line();
                    }
                    continue;
                }
                line = attr.line();
                marked |= re!(r"#\s*\[\s*(?:\w+::)*test(?:\s*\(|\s*\])").is_match(attr.s());
                ignored |= re!(r"#\s*\[\s*ignore\b").is_match(attr.s());
                test |= marked || re!(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]").is_match(attr.s());
            }
        }
        if !matches!(n.kind(), "function_item" | "method_declaration") {
            stack.extend(n.children().into_iter().rev().map(|x| (x, test)));
            continue;
        }
        if test
            && ((rust && !marked)
                || (!rust && !re!(r"@(?:Test|ParameterizedTest)\b").is_match(n.s())))
        {
            continue;
        }
        let Some(body) = n.field("body") else {
            continue;
        };
        let name = n.val("name");
        let content = re!(r"(?m)//[^\n]*|/\*[\s\S]*?\*/").replace_all(body.s(), " ");
        let desc = format!(
            "{} {} {}",
            rank::plain(name),
            rank::plain(stem(file)),
            rank::plain(&content)
                .split_whitespace()
                .take(95)
                .collect::<Vec<_>>()
                .join(" ")
        );
        let calls = re!(r"\b([A-Za-z_]\w*)\s*\(")
            .captures_iter(&content)
            .map(|m| m[1].to_owned())
            .collect();
        let mut method = Method {
            file: file.to_owned(),
            name: name.to_owned(),
            line,
            body: body.s().to_owned(),
            first: body.line(),
            calls,
            desc,
            ignored,
            ..Default::default()
        };
        if !body.0.has_error() {
            if test {
                if rust {
                    rust_checks(body, &mut method);
                } else {
                    java_checks(body, &mut method);
                }
            } else {
                if !rust && let Some(owner) = n.parent().and_then(N::parent) {
                    method.owner = owner.val("name").to_owned();
                }
                method.returns = returns(body);
            }
        }
        for prev in n.attrs().filter(|v| v.kind() != "attribute_item") {
            let item = json!({"line":prev.line(),"text":prev.s().trim_end()});
            if prev.s().starts_with("///") || prev.s().starts_with("/**") {
                method.docs.push(item);
            } else {
                method.comments.push(item);
            }
        }
        let mut clean = body.s().as_bytes().to_owned();
        for child in body.all() {
            if matches!(child.kind(), "line_comment" | "block_comment") {
                method
                    .comments
                    .push(json!({"line":child.line(),"text":child.s()}));
                let start = child.0.start_byte() - body.0.start_byte();
                for b in &mut clean[start..start + child.s().len()] {
                    if *b != b'\n' {
                        *b = b' ';
                    }
                }
            } else if matches!(child.kind(), "method_invocation" | "call_expression")
                && let Some(target) = child.field("name").or_else(|| child.field("function"))
            {
                method.syntax_calls.insert(
                    target
                        .s()
                        .rsplit(['.', ':'])
                        .next()
                        .unwrap_or("")
                        .to_owned(),
                );
            }
        }
        method.clean = String::from_utf8(clean).unwrap_or_default();
        out.push(method, test);
    }
}

fn returns(body: N) -> Vec<Value> {
    let mut stack = vec![(body, Vec::<Value>::new())];
    let mut out = vec![];
    while let Some((node, guards)) = stack.pop() {
        match node.kind() {
            "lambda_expression" | "closure_expression" | "class_body" | "method_declaration"
            | "function_item" | "async_block" | "const_block" => continue,
            "return_statement" | "return_expression" => {
                out.push(json!({"line":node.line(),"guards":guards}));
                continue;
            }
            _ => (),
        }
        for child in node.children().into_iter().rev() {
            let mut path = guards.clone();
            if matches!(node.kind(), "if_statement" | "if_expression") {
                for (field, arm) in [("consequence", "then"), ("alternative", "else")] {
                    if node.field(field) == Some(child) {
                        path.push(json!({"line":node.line(),"arm":arm}));
                    }
                }
            }
            stack.push((child, path));
        }
    }
    out
}

fn rust_checks(body: N, m: &mut Method) {
    let mut stack = vec![body];
    while let Some(node) = stack.pop() {
        if node.kind() == "function_item" {
            continue;
        }
        if node.kind() != "macro_invocation" {
            stack.extend(node.children());
            continue;
        }
        let mut operands = match node.val("macro").rsplit("::").next() {
            Some("assert") => 1,
            Some("assert_eq" | "assert_ne") => 2,
            _ => continue,
        };
        let Some(group) = node.children().last().copied() else {
            continue;
        };
        let tokens = group.0.children(&mut group.0.walk()).collect::<Vec<_>>();
        for pair in tokens.windows(2) {
            if pair[0].kind() == "," {
                operands -= 1;
                if operands == 0 {
                    break;
                }
            }
            if pair[0].kind() == "identifier"
                && pair[1].kind() == "token_tree"
                && text(pair[1], body.1).starts_with('(')
            {
                m.checks
                    .entry(text(pair[0], body.1).to_owned())
                    .or_default()
                    .insert(node.line());
            }
        }
    }
}

fn java_checks(body: N, m: &mut Method) {
    let mut receivers = HashMap::new();
    let mut results = HashMap::new();
    for stmt in body.children() {
        if stmt.kind() == "local_variable_declaration" {
            for var in stmt.children() {
                let Some(v) = var.field("value") else {
                    continue;
                };
                if v.kind() == "object_creation_expression" {
                    receivers.insert(var.val("name"), v.val("type"));
                } else if v.kind() == "method_invocation"
                    && stmt.children().iter().any(|n| {
                        n.kind() == "modifiers" && n.s().split_whitespace().any(|x| x == "final")
                    })
                {
                    results.insert(var.val("name"), v);
                }
            }
            continue;
        }
        if stmt.kind() != "expression_statement" {
            continue;
        }
        let mut current = stmt.first();
        let mut checks = vec![];
        while let Some(node) = current.filter(|n| n.kind() == "method_invocation") {
            let Some(name) = node.field("name") else {
                break;
            };
            if name.s() == "assertThat" {
                let Some(args) = node.field("arguments") else {
                    break;
                };
                let Some(subject) = args.first().filter(|x| {
                    x.kind() == "method_invocation"
                        && !checks.is_empty()
                        && args.0.named_child_count() == 1
                }) else {
                    break;
                };
                let alias = subject.val("object");
                let call = results.get(alias).copied().unwrap_or(subject);
                if let Some(owner) = receivers.get(call.val("object")) {
                    checks.reverse();
                    m.observations.push(json!({
                        "call": call.line(),
                        "name": call.val("name"),
                        "owner": owner,
                        "checks": checks,
                        "via": if results.contains_key(alias){"final_local_member"}else{"direct"}
                    }));
                }
                break;
            }
            if re!(r"^(?:is|has|contains|doesNot|matches|satisfies)[A-Z]").is_match(name.s()) {
                checks.push(json!({"line":name.line(),"name":name.s()}));
            }
            current = node.field("object");
        }
    }
}

#[test]
fn multiline_claim() {
    let q = sentences(
        "README.md",
        "When empty,\nreturn null.\n\n```\nnever emit this.\n```",
        0,
        false,
        None,
    );
    assert_eq!(q.len(), 1);
    assert_eq!(q[0]["lines"], json!([1, 2]));
}
