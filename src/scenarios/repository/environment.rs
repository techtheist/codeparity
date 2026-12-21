//! Compare key names only. Follow Python imports from a unique entry point, abstaining on dynamic consumers.
use super::*;
type Keys<'a> = BTreeMap<&'a str, usize>;
fn keys(text: &str) -> Option<Keys<'_>> {
    let mut keys = Keys::new();
    for (i, line) in numbered(text) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let m = re!(r"^(?:export\s+)?([A-Za-z_][A-Za-z0-9_]{0,100})\s*=\s*(.*)$").captures(line)?;
        if keys.insert(m.get(1)?.as_str(), i).is_some() {
            return None;
        }
        if m[2].starts_with(['\'', '"']) && !re!(r#"^(?:".*"|'.*')(?:\s+#.*)?$"#).is_match(&m[2]) {
            return None;
        }
    }
    (!keys.is_empty()).then_some(keys)
}
fn valid(k: &str) -> bool {
    re!(r"^[A-Z][A-Z0-9_]{1,100}$").is_match(k)
}
fn close(left: &str, right: &str) -> bool {
    left.contains('_')
        && left.len().min(right.len()) >= 7
        && left.len().abs_diff(right.len()) <= 1
        && strsim::levenshtein(left, right) == 1
}
#[derive(Default)]
struct Usage<'a> {
    template: &'a str,
    keys: Keys<'a>,
    claims: Vec<(&'a Path, usize, &'a str)>,
    reads: Vec<(&'a Path, usize, &'a str)>,
    entries: Vec<(PathBuf, &'a Path, usize)>,
    imports: HashMap<&'a Path, BTreeSet<PathBuf>>,
    unknown: bool,
}
impl<'a> Usage<'a> {
    fn compare(&mut self, a: &mut Audit, key: &'a str, path: &'a Path, line: usize, indexed: bool) {
        if !valid(key) {
            return;
        }
        self.reads.push((path, line, key));
        let rule = "env-template-key";
        let read = site(path, line, "environment lookup");
        if let Some(row) = self.keys.get(key) {
            a.count(rule);
            link(
                a,
                rule,
                key,
                vec![read, site(self.template, *row, "example key")],
            );
            return;
        }
        let mut near = self
            .keys
            .iter()
            .filter(|(k, _)| self.keys.len() <= 500 && valid(k) && close(key, k));
        let (message, reference) = if let Some((other, row)) = near.next()
            && near.next().is_none()
        {
            (
                format!(
                    "The code reads {key}. The example lists {other} instead. Check whether both names are intended."
                ),
                site(self.template, *row, "similar example key"),
            )
        } else if indexed {
            (
                format!(
                    "The code indexes {key}, absent from the example. Check whether the deployment supplies it."
                ),
                site(
                    self.template,
                    *self.keys.values().min().unwrap(),
                    "example key list",
                ),
            )
        } else {
            return;
        };
        a.count(rule);
        review(
            a,
            rule,
            key,
            message,
            vec![read, reference],
            Some(Path::new(self.template)),
        );
    }
    fn module(&mut self, repo: &Repo, p: &'a Path, s: &str, root: Node<'_>) {
        if self.claims.is_empty() {
            return;
        }
        if name(p) == "__main__.py" {
            self.entries.push((p.to_owned(), p, 1));
        }
        for node in nodes(root) {
            if node.kind() == "if_statement"
                && node.parent() == Some(root)
                && re!(r#"^__name__\s*==\s*['"]__main__['"]$"#).is_match(value(
                    node,
                    "condition",
                    s,
                ))
            {
                self.entries.push((p.to_owned(), p, row(node)));
            }
            if node.kind() == "wildcard_import"
                || node.kind() == "call"
                    && matches!(
                        value(node, "function", s).rsplit('.').next(),
                        Some("__import__" | "import_module" | "load_dotenv" | "exec")
                    )
            {
                self.unknown = true;
            }
            if matches!(node.kind(), "import_statement" | "import_from_statement")
                && let Some(scope) = node.parent()
            {
                let aliases = python::imports(repo, p, s, scope);
                for (target, _, _) in aliases.into_values() {
                    let edges = self.imports.entry(p).or_default();
                    edges.extend(initializers(repo, &target));
                    edges.insert(target);
                }
            }
        }
    }
    fn python(&mut self, a: &mut Audit, p: &'a Path, s: &'a str, root: Node<'_>) {
        let mut names = HashMap::new();
        for stmt in children(root) {
            let from =
                stmt.kind() == "import_from_statement" && value(stmt, "module_name", s) == "os";
            if !from && stmt.kind() != "import_statement" {
                continue;
            }
            for item in stmt.children_by_field_name("name", &mut stmt.walk()) {
                let (id, alias) = if item.kind() == "aliased_import" {
                    (value(item, "name", s), value(item, "alias", s))
                } else {
                    (text(item, s), text(item, s))
                };
                if from {
                    names.insert(alias, format!("os.{id}"));
                } else if id == "os" {
                    names.insert(alias, "os".into());
                }
            }
        }
        if names.is_empty() {
            return;
        }
        let all = nodes(root);
        for &n in &all {
            match n.kind() {
                "parameters" | "lambda_parameters" => {
                    for v in children(n) {
                        let id = if v.kind() == "identifier" {
                            text(v, s)
                        } else if v.kind() == "typed_parameter" {
                            v.named_child(0).map_or("", |x| text(x, s))
                        } else {
                            value(v, "name", s)
                        };
                        names.remove(id);
                    }
                }
                "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
                    names.remove(value(n, "left", s));
                }
                "named_expression" => {
                    names.remove(value(n, "name", s));
                }
                "delete_statement" => {
                    for id in children(n) {
                        names.remove(text(id, s));
                    }
                }
                _ => (),
            }
        }
        for n in all {
            let (expr, arg, indexed) = match n.kind() {
                "subscript" if !written(n) => (value(n, "value", s), field(n, "subscript"), true),
                "call" => (
                    value(n, "function", s),
                    field(n, "arguments").and_then(|args| args.named_child(0)),
                    false,
                ),
                _ => continue,
            };
            let Some(arg) = arg else { continue };
            let head = expr.split('.').next().unwrap();
            let Some(root) = names.get(head) else {
                continue;
            };
            let full = format!("{}{}", root, &expr[head.len()..]);
            if !matches!(
                (full.as_str(), indexed),
                ("os.environ", true) | ("os.getenv" | "os.environ.get", false)
            ) {
                continue;
            }
            if let Some(key) = defaults::literal(arg, s) {
                self.compare(a, key, p, row(n), indexed);
            } else if !matches!(arg.kind(), "integer" | "none" | "true" | "false") {
                self.unknown = true;
            }
        }
    }
    fn source(&mut self, a: &mut Audit, p: &'a Path, s: &'a str, root: Node<'_>) {
        let (pattern, kind) = match ext(p) {
            "go" => (
                re!(r#"os\.(?:Getenv|LookupEnv)\("([A-Z0-9_]+)"\)"#),
                "call_expression",
            ),
            "rs" => (
                re!(r#"(?:std::)?env::var\("([A-Z0-9_]+)"\)"#),
                "call_expression",
            ),
            "java" => (
                re!(r#"System\.getenv\("([A-Z0-9_]+)"\)"#),
                "method_invocation",
            ),
            "ts" | "js" | "mjs" => (
                re!(r#"\bprocess\.env(?:\.([A-Z0-9_]+)\b|\[['"]([A-Z0-9_]+)['"]\])"#),
                "member_expression",
            ),
            _ => return,
        };
        if !self.claims.is_empty()
            && re!(r"\bprocess\.env\b|(?:os\.(?:Getenv|LookupEnv)|env::var|System\.getenv)\s*\(")
                .find_iter(s)
                .any(|m| {
                    pattern
                        .find_at(s, m.start())
                        .is_none_or(|v| v.start() != m.start())
                })
        {
            self.unknown = true;
        }
        for m in pattern.captures_iter(s) {
            let span = m.get(0).unwrap();
            let Some(n) = root.named_descendant_for_byte_range(span.start(), span.end()) else {
                continue;
            };
            if n.byte_range() != span.range()
                || !(n.kind() == kind
                    || (kind == "member_expression" && n.kind() == "subscript_expression"))
                || written(n)
            {
                continue;
            }
            let key = m.get(1).or_else(|| m.get(2)).unwrap().as_str();
            self.compare(a, key, p, row(n), false);
        }
    }
    fn finish(self, repo: &Repo, a: &mut Audit, dir: &Path) {
        if self.unknown
            || self.claims.is_empty()
            || !a.errors.is_empty()
            || (self.reads.is_empty() && self.entries.len() != 1)
        {
            return;
        }
        let mut reachable = HashSet::new();
        let entry = if let [(start, file, line)] = self.entries.as_slice() {
            let mut pending = initializers(repo, start);
            pending.push(start.clone());
            while let Some(path) = pending.pop() {
                if reachable.insert(path.clone())
                    && let Some(edges) = self.imports.get(path.as_path())
                {
                    pending.extend(edges.iter().cloned());
                }
            }
            Some((start, site(file, *line, "Python entry point")))
        } else {
            None
        };
        for (doc, line, key) in self.claims {
            let mut refs = vec![
                site(doc, line, "documentation"),
                site(self.template, self.keys[key], "example key"),
            ];
            let readers: Vec<_> = self.reads.iter().filter(|(_, _, k)| *k == key).collect();
            let (rule, msg) = if readers.is_empty() {
                if let Some((_, r)) = &entry {
                    refs.push(r.clone());
                } else {
                    let (p, i, _) = self.reads[0];
                    refs.push(site(p, i, "other environment lookup"));
                }
                (
                    "env-no-consumer",
                    format!(
                        "{key} is documented and listed in {}. No literal read was found in the indexed application under {}. Check dynamic and external consumers.",
                        self.template,
                        path_str(dir)
                    ),
                )
            } else if let Some((start, r)) = &entry
                && readers
                    .iter()
                    .all(|(p, _, _)| ext(p) == "py" && !reachable.contains(*p))
            {
                refs.push(r.clone());
                refs.extend(
                    readers
                        .iter()
                        .map(|(p, i, _)| site(p, *i, "environment lookup")),
                );
                (
                    "env-detached-reader",
                    format!(
                        "No static import path connects {} to the modules reading {key}. Check plugins and other entry points.",
                        start.display()
                    ),
                )
            } else {
                continue;
            };
            a.count(rule);
            review(a, rule, key, msg, refs, scope(dir));
        }
    }
}
fn written(node: Node<'_>) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == "delete_statement"
            || matches!(
                p.kind(),
                "assignment"
                    | "augmented_assignment"
                    | "assignment_expression"
                    | "augmented_assignment_expression"
            ) && field(p, "left") == Some(node)
    })
}
fn initializers(repo: &Repo, p: &Path) -> Vec<PathBuf> {
    parent(p)
        .ancestors()
        .map(|d| d.join("__init__.py"))
        .filter(|x| repo.files.contains_key(x))
        .collect()
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let mut scopes = BTreeMap::new();
    for (p, s) in repo
        .auxiliary
        .iter()
        .filter(|(p, _)| matches!(name(p), ".env.example" | ".env.sample"))
    {
        let entry = keys(s).map(|keys| Usage {
            template: path_str(p),
            keys,
            ..Usage::default()
        });
        scopes
            .entry(parent(p))
            .and_modify(|v| *v = None)
            .or_insert(entry);
    }
    if scopes.is_empty() {
        return;
    }
    for (p, s) in docs(repo) {
        let mut dir = parent(p);
        if name(dir) == "docs" && !scopes.contains_key(dir) {
            dir = parent(dir);
        }
        let Some(Some(u)) = scopes.get_mut(dir) else {
            continue;
        };
        for (i, line, _) in contents(s, false, false) {
            if let Some(m)=re!(r"^(?i: *(?:[-*] +)?(?:set|provide|configure|export|required(?: environment variable)?:?) +)`?([A-Z][A-Z0-9_]{1,100})`?(?:[ =:.]|$)").captures(line)&&u.keys.contains_key(&m[1]){u.claims.push((p,i,m.get(1).unwrap().as_str()))}
        }
        for (rule, i, key, _) in defaults::table(s) {
            if rule == "env-default" && u.keys.contains_key(key) {
                u.claims.push((p, i, key));
            }
        }
    }
    if let Some(Some(root)) = scopes.get_mut(Path::new(""))
        && !root.claims.is_empty()
    {
        for (_, file, _, line) in syntax::entries(repo) {
            root.entries.push((file, Path::new("pyproject.toml"), line));
        }
    }
    for (p, s, tree) in sources(repo) {
        let file = stem(p);
        if file.starts_with("test_")
            || file.ends_with("_test")
            || file.ends_with(".spec")
            || file.ends_with(".test")
            || p.iter().any(|x| {
                matches!(
                    x.to_str(),
                    Some("tests" | "test" | "examples" | "fixtures" | "__tests__")
                )
            })
        {
            continue;
        }
        for dir in parent(p).ancestors() {
            if let Some(scope) = scopes.get_mut(dir) {
                if let Some(u) = scope {
                    if ext(p) == "py" {
                        u.module(repo, p, s, tree);
                        u.python(a, p, s, tree);
                    } else {
                        u.source(a, p, s, tree);
                    }
                }
                break;
            }
            if ["package.json", "pyproject.toml", "go.mod"]
                .iter()
                .any(|n| repo.auxiliary.contains_key(&dir.join(n)))
            {
                break;
            }
        }
    }
    for (dir, scope) in scopes {
        if let Some(u) = scope {
            u.finish(repo, a, dir);
        }
    }
}
#[test]
fn reject_ambiguous_templates() {
    assert!(keys("APP_PORT=123\nAPP_PORT=234").is_none());
    assert!(close("SERVICE_PORT", "SERVICE_PORTT"));
    assert!(!close("PORT", "PORTS"));
}
