//! Index named functions, tests and documentation links in a single snapshot.
//! Keep calls, direct assertions and delegated assertions separate. Ambiguous
//! names never supply evidence. Hash tokens without whitespace or docstrings.
use super::*;
use sha2::{Digest, Sha256};
mod python;
mod tests;
use python::Python;
use tests::{Call, Test};
fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))[..24].to_owned()
}
fn loc(path: &Path, line: usize) -> Value {
    json!({"path":path,"line":line})
}
fn family(p: &Path) -> &str {
    match ext(p) {
        "js" | "mjs" | "ts" => "script",
        s => s,
    }
}
fn test_path(p: &Path) -> bool {
    folder(p).iter().any(|s| {
        matches!(
            s.to_str(),
            Some("test" | "tests" | "__tests__" | "testing" | "spec" | "specs")
        )
    }) || re!(r"^test_|_test$|Tests?$|[.]spec$|[.]test$")
        .is_match(&p.file_stem().unwrap_or_default().to_string_lossy())
}
fn support(p: &Path) -> bool {
    test_path(p)
        || folder(p).iter().any(|s| {
            matches!(
                s.to_str(),
                Some(
                    "example"
                        | "examples"
                        | "research"
                        | "eval"
                        | "benches"
                        | "benchmarks"
                        | "scripts"
                        | "tools"
                        | "fixtures"
                        | "experiments"
                        | "migrations"
                        | "demo"
                        | "demos"
                        | "samples"
                        | "docs"
                        | "generated"
                        | "__fixtures__"
                        | "testdata"
                )
            )
        })
}
fn function(n: N) -> bool {
    matches!(
        n.kind(),
        "function_definition"
            | "function_item"
            | "method_declaration"
            | "constructor_declaration"
            | "function_declaration"
            | "method_definition"
            | "arrow_function"
            | "function_expression"
    )
}
fn call_target(n: N) -> Option<N> {
    matches!(
        n.kind(),
        "call_expression" | "call" | "method_invocation" | "object_creation_expression"
    )
    .then(|| {
        n.f("function")
            .or_else(|| n.f("name"))
            .or_else(|| n.f("type"))
    })
    .flatten()
}
fn tokens(root: N<'_>, java: bool) -> impl Iterator<Item = N<'_>> {
    let mut stack = vec![root];
    std::iter::from_fn(move || {
        while let Some(n) = stack.pop() {
            if matches!(n.kind(), "comment" | "line_comment" | "block_comment")
                || comments::docstring(n)
            {
                continue;
            }
            if n.0.child_count() == 0 || n.kind() == "string_literal" && java {
                return Some(n);
            }
            stack.extend(n.all().into_iter().rev());
        }
        None
    })
}

#[derive(Default)]
struct Product {
    row: Value,
    calls: BTreeSet<String>,
    tests: BTreeSet<String>,
    docs: Vec<String>,
}
impl Product {
    fn path(&self) -> &Path {
        Path::new(self.row["path"].as_str().unwrap())
    }
    fn line(&self) -> usize {
        self.row["line"].as_u64().unwrap() as usize
    }
    fn has(&self, k: &str) -> bool {
        !self.row[k].as_array().unwrap().is_empty()
    }
    fn push(&mut self, k: &str, v: Value) {
        self.row[k].as_array_mut().unwrap().push(v);
    }
}
#[derive(Default)]
struct Inventory {
    products: Vec<Product>,
    tests: Vec<Test>,
    by_name: HashMap<(String, String), Vec<usize>>,
    by_site: HashMap<PathBuf, HashMap<usize, usize>>,
    by_symbol: HashMap<(PathBuf, String), Vec<usize>>,
    aliases: Python,
    support: usize,
    go_comments: Vec<Value>,
    unresolved: Vec<Value>,
    hygiene: Vec<Value>,
    delegated: Vec<Value>,
}
fn issue(kind: &str, path: &Path, line: usize, detail: &str) -> Value {
    json!({"rule":kind,"path":path,"line":line,"message":detail})
}
fn index_product(
    path: &Path,
    n: N,
    body: N,
    name: &str,
    line: usize,
    public: bool,
    owner: &[&str],
) -> Product {
    let symbol = owner
        .iter()
        .copied()
        .chain([name])
        .collect::<Vec<_>>()
        .join(".");
    let params = n.f("parameters");
    let arg = params
        .and_then(|p| p.code().next())
        .map_or("", N::s)
        .split(':')
        .next()
        .unwrap_or_default()
        .trim();
    let hash = digest(
        &params
            .into_iter()
            .chain([body])
            .flat_map(|n| tokens(n, ext(path) == "java"))
            .map(N::s)
            .collect::<Vec<_>>()
            .join("\0"),
    );
    let mut calls = BTreeSet::new();
    let mut errors = vec![];
    let mut outcomes = vec![];
    let mut bounds = vec![];
    for child in body.walk() {
        if matches!(child.kind(), "raise_statement" | "throw_statement") {
            errors.push(child.row());
        }
        if matches!(
            child.kind(),
            "return_statement"
                | "return_expression"
                | "raise_statement"
                | "throw_statement"
                | "yield_expression"
        ) {
            outcomes.push(child.row());
        }
        if matches!(child.kind(), "comparison_operator" | "binary_expression")
            && child.s().len() < 120
            && let Some(m) =
                re!(r"^([A-Za-z_]\w*)\s*(?:>=?|<=?|==|!=)\s*(-?[0-9]{1,15})$").captures(child.s())
            && &m[1] == arg
        {
            bounds.push(
                json!({"line":child.row(),"value":m[2].parse::<i64>().unwrap(),"tested":false}),
            );
        }
        if let Some(target) = call_target(child)
            && (target.kind() == "identifier" || ext(path) == "py" && target.kind() == "attribute")
        {
            let target = target.s();
            if !owner.is_empty()
                && let Some(tail) = target
                    .strip_prefix("self.")
                    .or_else(|| target.strip_prefix("cls."))
            {
                calls.insert(format!("{}.{tail}", owner.join(".")));
            } else {
                calls.insert(target.to_string());
            }
        }
    }
    let row = json!({"path":path,"line":line,"name":name,"symbol":symbol,"public":public,"end":n.end(),"docs":[],"tests":[],"comments":[],"assertions":[],"examples":[],"boundaries":bounds,"negative":[],"errors":errors,"outcomes":outcomes,"behavior":[],"indirect":[],"indirect_tests":[],"indirect_assertions":[],"code_hash":hash});
    Product {
        row,
        calls,
        ..Default::default()
    }
}

impl Inventory {
    /// Separate product functions from tests and supporting code before matching evidence.
    /// Published Python entry points can bring a script into the product inventory.
    fn index(&mut self, path: &Path, root: N, published: bool) {
        if ext(path) == "go" {
            for (note, placement, target) in comments::attachments(root, false, false) {
                let kind = if placement == "leading" && target.is_some_and(function) {
                    "documentation"
                } else {
                    placement
                };
                self.go_comments.push(json!({"path":path,"line":note.row(),"placement":kind,"text":note.s(),"target":target.map(|t|json!({"line":t.row()}))}));
            }
        }
        for n in root.walk().filter(|n| function(*n)) {
            let Some(body) = n.f("body") else { continue };
            let Some((decl, name, js_test)) = tests::definition(n) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let line = decl.symbol().unwrap_or(decl).row();
            let (test, ignored, public) = tests::classify(path, n, body, name, js_test);
            if test {
                self.tests.push(tests::collect(
                    path,
                    body,
                    line,
                    name,
                    ignored,
                    &self.aliases,
                ));
                continue;
            }
            let mut owner = vec![];
            let mut supporting = support(path);
            for p in n.parents() {
                if matches!(
                    p.kind(),
                    "class_definition" | "class_declaration" | "impl_item" | "mod_item"
                ) {
                    let label = p.f("name").or_else(|| p.f("type")).map_or("", N::s);
                    supporting |= ext(path) == "rs" && matches!(label, "test" | "tests");
                    owner.push(label);
                }
                supporting |= function(p);
            }
            if supporting && !published {
                self.support += 1;
                continue;
            }
            owner.reverse();
            let product = index_product(path, n, body, name, line, public, &owner);
            let id = self.products.len();
            self.by_name
                .entry((family(path).into(), name.into()))
                .or_default()
                .push(id);
            self.by_site
                .entry(path.into())
                .or_default()
                .insert(line, id);
            self.by_symbol
                .entry((path.into(), product.row["symbol"].as_str().unwrap().into()))
                .or_default()
                .push(id);
            self.products.push(product);
        }
    }
    fn resolve(&self, path: &Path, target: &str) -> Option<usize> {
        if ext(path) == "py" {
            let (file, name) = self.aliases.resolve(path, target)?;
            let ids = self
                .by_symbol
                .get(&(file.clone(), name.clone()))
                .or_else(|| self.by_symbol.get(&(file, format!("{name}.__init__"))))?;
            return if let [i] = ids.as_slice() {
                Some(*i)
            } else {
                None
            };
        }
        let name = target.rsplit('.').next()?.rsplit("::").next()?;
        let module = target.rsplit_once('.').map(|(prefix, _)| prefix);
        let symbol = |i: usize| self.products[i].row["symbol"].as_str().unwrap();
        let mut ids = self
            .by_name
            .get(&(family(path).into(), name.into()))?
            .clone();
        if ext(path) == "rs" && module.is_some() {
            ids.retain(|&i| symbol(i).contains('.'));
        }
        if ids.len() > 1 {
            let mut local = ids.iter().filter(|&&i| self.products[i].path() == path);
            if let Some(&i) = local.next()
                && local.next().is_none()
            {
                return Some(i);
            }
            if let Some(prefix) = module {
                ids.retain(|&i| symbol(i).ends_with(&format!("{prefix}.{name}")));
            }
        }
        if let [i] = ids[..] { Some(i) } else { None }
    }
    fn comments(&mut self, a: &Audit) {
        let mut cursors = HashMap::<&Path, usize>::new();
        let mut files = HashMap::<PathBuf, Vec<usize>>::new();
        for (i, p) in self.products.iter().enumerate() {
            files.entry(p.path().into()).or_default().push(i);
        }
        let mut notes = a.comment_map.iter().collect::<Vec<_>>();
        notes.sort_by_cached_key(|note| {
            let path = Path::new(note["path"].as_str().unwrap());
            (folder(path).to_owned(), path.to_owned())
        });
        for n in notes.into_iter().chain(&self.go_comments) {
            let path = Path::new(n["path"].as_str().unwrap());
            let raw = n["text"].as_str().unwrap();
            let line = n["line"].as_u64().unwrap() as usize;
            if re!(r"\b(?:TODO|FIXME)\b").is_match(raw) {
                self.hygiene.push(issue(
                    "todo",
                    path,
                    line,
                    "Check whether the TODO or FIXME still applies.",
                ));
            }
            if re!(r"^(?:#|//)\s*(?:def |fn |return |if\s*\(|let \w+\s*=)").is_match(raw) {
                self.hygiene.push(issue(
                    "commented-code",
                    path,
                    line,
                    "Possible commented-out code. Check whether it is an example.",
                ));
            }
            let Some(target) = n["target"]["line"].as_u64() else {
                self.unresolved.push(loc(path, line));
                continue;
            };
            let doc = n["placement"] == "documentation";
            let mut id = self
                .by_site
                .get(path)
                .and_then(|index| index.get(&(target as usize)))
                .copied();
            if !doc
                && id.is_none()
                && let Some(items) = files.get(path)
            {
                let cursor = cursors.entry(path).or_default();
                while *cursor < items.len()
                    && self.products[items[*cursor]].row["end"].as_u64().unwrap() < line as u64
                {
                    *cursor += 1;
                }
                id = items
                    .get(*cursor)
                    .filter(|&&i| self.products[i].line() <= line)
                    .copied();
            }
            let Some(i) = id else { continue };
            let p = &mut self.products[i];
            p.push(if doc { "docs" } else { "comments" }, loc(path, line));
            if BEHAVIOR.is_match(raw) {
                p.push("behavior", loc(path, line));
            }
            if raw.contains(">>> ") || re!(r"(?i)\bexamples?\s*:").is_match(raw) {
                p.push("examples", loc(path, line));
            }
            if doc {
                p.docs.push(digest(raw));
            }
        }
    }
    /// Resolve Markdown references against names and qualified symbols. An ambiguous
    /// reference must not give every function with the same name documentation credit.
    fn docs(&mut self, repo: &Repo, entries: &[(String, PathBuf, String, usize)]) {
        let mut names = HashMap::<String, HashSet<usize>>::new();
        for (i, p) in self.products.iter_mut().enumerate() {
            let name = p.row["name"].as_str().unwrap().to_string();
            let symbol = p.row["symbol"].as_str().unwrap();
            names.entry(name.clone()).or_default().insert(i);
            names.entry(symbol.into()).or_default().insert(i);
            let mut module = p.path().with_extension("");
            if module.ends_with("__init__") {
                module.pop();
            }
            let parts = module.iter().filter_map(|s| s.to_str()).collect::<Vec<_>>();
            for start in 0..parts.len() {
                names
                    .entry(format!("{}.{symbol}", parts[start..].join(".")))
                    .or_default()
                    .insert(i);
            }
            for (cmd, file, func, _) in entries {
                if func == &name && p.path() == file {
                    names.entry(cmd.clone()).or_default().insert(i);
                    p.row["public"] = json!(true);
                }
            }
        }
        for (path, data) in repo.files.iter().filter(|(p, _)| ext(p) == "md") {
            let mut fence = None;
            for (i, raw) in data.lines().enumerate() {
                let line = i + 1;
                if let Some(m) = re!(r"^ {0,3}(`{3,}|~{3,})").captures(raw) {
                    let marker = m.get(1).unwrap().as_str();
                    if let Some(open) = fence {
                        if marker.starts_with(open) {
                            fence = None;
                        }
                    } else {
                        fence = Some(marker);
                    }
                    continue;
                }
                if raw.chars().count() > 2048 || raw.starts_with("    ") || raw.starts_with('>') {
                    continue;
                }
                if fence.is_none() {
                    for m in re!(r"\[[^\]\n]+\]\(([-\w./]+\.[a-zA-Z0-9]+)(?:#[^)\s]+)?\)")
                        .captures_iter(raw)
                    {
                        if raw[..m.get(0).unwrap().start()].ends_with('!') {
                            continue;
                        }
                        let dest = Path::new(&m[1]);
                        if dest.is_absolute() || dest.iter().any(|s| s == "..") {
                            continue;
                        }
                        let target = folder(path).join(dest);
                        if !repo.files.contains_key(&target)
                            && repository::state(repo, &target) == Some(false)
                        {
                            self.hygiene.push(issue(
                                "missing-link",
                                path,
                                line,
                                &format!(
                                    "Local Markdown target {} did not resolve.",
                                    dest.display()
                                ),
                            ));
                        }
                    }
                }
                let mut hits = BTreeMap::<usize, bool>::new();
                for m in re!(r"\w+(?:(?:[.]|::)\w+)*").find_iter(raw) {
                    if raw[..m.start()].ends_with('.') {
                        continue;
                    }
                    let call = raw[m.end()..].trim_start().starts_with('(');
                    if !call && (fence.is_some() || !raw.contains(&format!("`{}`", m.as_str()))) {
                        continue;
                    }
                    let Some(ids) = names.get(&m.as_str().replace("::", ".")) else {
                        continue;
                    };
                    let mut matches = ids.iter().filter(|&&i| {
                        ids.len() == 1
                            || raw.contains(self.products[i].path().to_str().unwrap_or(""))
                    });
                    if let Some(&id) = matches.next()
                        && matches.next().is_none()
                    {
                        *hits.entry(id).or_default() |= call;
                    }
                }
                for (id, call) in hits {
                    let p = &mut self.products[id];
                    p.push("docs", loc(path, line));
                    if call {
                        p.push("examples", loc(path, line));
                    }
                    if BEHAVIOR.is_match(raw) {
                        p.push("behavior", loc(path, line));
                    }
                    p.docs.push(digest(raw));
                }
            }
        }
    }
}

/// Keep raw counts for threshold checks. A zero denominator means the metric is unavailable.
#[derive(serde::Serialize)]
struct Ratio {
    matched: usize,
    total: usize,
}

#[derive(serde::Serialize)]
struct CoverageMetrics {
    documentation: Ratio,
    matched_tests: Ratio,
    assertions: Ratio,
    indirect_assertions: Ratio,
    combined: Ratio,
    docs_and_assertions: Ratio,
    comments: Ratio,
    public_api: Ratio,
    behavior: Ratio,
    contracts: Ratio,
    resolution: Ratio,
    negative_tests: Ratio,
    boundaries: Ratio,
    examples: Ratio,
}

fn ratio(matched: usize, total: usize) -> Ratio {
    Ratio { matched, total }
}
fn contracts(a: &Audit, packets: &[(bool, Value)]) -> (usize, Ratio) {
    let location = |r: &Value| {
        matches!(
            r["rule"].as_str(),
            Some(
                "doc-line-reference"
                    | "doc-heading-reference"
                    | "doc-owner-target"
                    | "cli-entry"
                    | "sdk-import"
                    | "package-script"
                    | "build-target"
                    | "env-template-key"
                    | "guide-script-path"
                    | "doc-symbol-removed"
            )
        )
    };
    let mut checked = HashSet::new();
    for v in a.health["inconclusive"].as_array().into_iter().flatten() {
        checked.insert((v[0].as_str(), v[1].as_u64()));
    }
    for record in a
        .links
        .iter()
        .chain(a.items.values())
        .filter(|r| !location(r))
    {
        for e in record["evidence"].as_array().into_iter().flatten() {
            if matches!(
                e["role"].as_str(),
                Some(
                    "comment"
                        | "claim"
                        | "documentation"
                        | "doctest call"
                        | "example"
                        | "example call"
                        | "documented request"
                        | "installation command"
                        | "task description"
                        | "agent instruction"
                        | "documented exception"
                )
            ) {
                checked.insert((e["path"].as_str(), e["line"].as_u64()));
            }
        }
    }
    let matched = checked.len();
    for (_, packet) in packets {
        if packet["code_path"].is_null() || packet["code_path"] == packet["path"] {
            checked.insert((packet["path"].as_str(), packet["line"].as_u64()));
        }
    }
    (
        a.links.iter().filter(|r| location(r)).count(),
        ratio(matched, checked.len()),
    )
}

/// Build the evidence inventory before finding filters run. Only ambiguous names
/// without linked documentation or tests count against evidence resolution.
pub fn health(repo: &Repo, a: &mut Audit, packets: &[(bool, Value)]) {
    let mut index = Inventory::default();
    if let Some(h) = a.health["hygiene"].as_array() {
        index.hygiene = h.clone();
    }
    let scripts = entries(repo);
    let mut sources = roots(repo)
        .filter(|(_, r)| !r.0.has_error())
        .collect::<Vec<_>>();
    sources.sort_by_key(|(path, _)| (folder(path), *path));
    for (path, root) in sources {
        if ext(path) == "py" {
            index.aliases.add(repo, path, root);
        }
        index.index(
            path,
            root,
            scripts.iter().any(|(_, file, _, _)| file == path),
        );
    }
    index.comments(a);
    index.docs(repo, &scripts);
    index.match_tests();
    let mut states = json!({"both":0,"doc_only":0,"test_only":0,"neither":0,"unresolved_name":0});
    for p in &mut index.products {
        let ambiguous = index.by_name[&(
            family(p.path()).into(),
            p.row["name"].as_str().unwrap().into(),
        )]
            .len()
            > 1;
        let state = match (p.has("docs"), p.has("tests")) {
            (true, true) => "both",
            (true, false) => "doc_only",
            (false, true) => "test_only",
            _ if ambiguous => "unresolved_name",
            _ => "neither",
        };
        states[state] = json!(states[state].as_u64().unwrap() + 1);
        p.row["links"] = json!(state);
        p.docs.sort();
        p.row["docs_hash"] = json!(digest(&p.docs.concat()));
        p.row["tests_hash"] = json!(digest(&p.tests.iter().cloned().collect::<String>()));
    }
    let (attachment, contracts) = contracts(a, packets);
    let products = &index.products;
    let total = products.len();
    let metric = |key: &str| ratio(products.iter().filter(|p| p.has(key)).count(), total);
    let subset = |key: &str, include: fn(&Product) -> bool| {
        let mut all = 0;
        let mut matched = 0;
        for p in products.iter().filter(|p| include(p)) {
            all += 1;
            matched += usize::from(p.has(key));
        }
        ratio(matched, all)
    };
    let public = |p: &Product| p.row["public"] == true;
    let bounds = products
        .iter()
        .flat_map(|p| p.row["boundaries"].as_array().unwrap())
        .collect::<Vec<_>>();
    let metrics = CoverageMetrics {
        documentation: metric("docs"),
        matched_tests: metric("tests"),
        assertions: metric("assertions"),
        indirect_assertions: metric("indirect_assertions"),
        combined: ratio(states["both"].as_u64().unwrap() as usize, total),
        docs_and_assertions: ratio(
            products
                .iter()
                .filter(|p| p.has("docs") && p.has("assertions"))
                .count(),
            total,
        ),
        comments: metric("comments"),
        public_api: subset("docs", public),
        behavior: subset("behavior", |p| p.has("outcomes")),
        contracts,
        resolution: ratio(
            total - states["unresolved_name"].as_u64().unwrap() as usize,
            total,
        ),
        negative_tests: subset("negative", |p| p.has("errors")),
        boundaries: ratio(
            bounds.iter().filter(|v| v["tested"] == true).count(),
            bounds.len(),
        ),
        examples: subset("examples", public),
    };
    let mut counts = BTreeMap::new();
    for h in &index.hygiene {
        *counts.entry(h["rule"].as_str().unwrap()).or_insert(0) += 1;
    }
    a.health = json!({
    "functions":index.products.into_iter().map(|p|p.row).collect::<Vec<_>>(),"product_candidates":total,"support":index.support,"tests":index.tests.len(),
    "ignored_tests":index.tests.iter().filter(|t|t.ignored).count(),"product_links":states,"metrics":metrics,"delegated_assertions":index.delegated,
    "hygiene":index.hygiene,"maintenance_counts":counts,"unresolved_comments":index.unresolved,"agreements":a.links.len()-attachment,"attachment_links":attachment
    });
}
