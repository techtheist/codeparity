//! Compare FastAPI handlers to sibling requests, endpoint inventories and
//! OpenAPI 3 operations. Skip mounts and unresolved response overrides.
use super::super::repository::{contents, reference_section};
use super::*;
struct Route<'a> {
    file: &'a Path,
    f: N<'a>,
    dec: N<'a>,
    uri: String,
    method: String,
}
impl Route<'_> {
    fn single(&self) -> bool {
        self.f.decorators().count() == 1
    }
    fn status(&self) -> Option<(&str, usize)> {
        if !self.single()
            || self
                .dec
                .keywords()
                .any(|k| matches!(k.name(), "" | "responses"))
            || self
                .dec
                .keywords()
                .filter(|k| k.name() == "status_code")
                .count()
                != 1
        {
            return None;
        }
        let n = self.dec.kw("status_code");
        re!(r"^2[0-9]{2}$")
            .is_match(n.text())
            .then_some((n.text(), n.line()))
    }
    fn public(&self) -> bool {
        !self.f.name().starts_with('_')
            && !self
                .dec
                .keywords()
                .any(|k| k.name() == "include_in_schema" && !k.field("value").is("true"))
    }
    fn standard(&self) -> bool {
        matches!(
            self.method.to_ascii_uppercase().as_str(),
            "GET" | "PUT" | "POST" | "PATCH" | "DELETE"
        )
    }
    fn documented(
        &self,
        a: &mut Audit,
        rule: &str,
        subject: &str,
        source: Value,
        expected: &str,
        declared: &str,
    ) {
        let role = if rule == "guide-http-method" {
            "route"
        } else {
            "declared status"
        };
        let line = if role == "route" {
            self.dec.line()
        } else {
            self.dec.kw("status_code").line()
        };
        let scope = format!(
            "({}, {})",
            quote(source["path"].as_str().unwrap()),
            quote(&self.file.to_string_lossy())
        );
        compare(
            a,
            rule,
            subject,
            expected == declared,
            format!(
                "For {subject}, the documentation specifies {expected}. The FastAPI route declares {declared}. Check the service version and response overrides."
            ),
            vec![source, site(self.file, line, role)],
            Some(Path::new(&scope)),
        );
    }
    /// Check one explicit success response and unambiguous query parameter requirements.
    fn openapi(&self, a: &mut Audit, spec: &Path, data: &str, obj: &Value) {
        let entry = &obj["paths"][&self.uri];
        let op = &entry[&self.method];
        if !obj["openapi"].as_str().is_some_and(|s| s.starts_with("3."))
            || !op.is_object()
            || op.get("$ref").is_some()
            || entry.get("$ref").is_some()
            || entry.get("parameters").is_some()
        {
            return;
        }
        let mut hits = data
            .lines()
            .enumerate()
            .flat_map(|(i, s)| {
                re!(r#""(/[^"\\]*)"\s*:"#)
                    .captures_iter(s)
                    .map(move |c| (i + 1, c))
            })
            .filter(|(_, c)| c[1] == self.uri);
        let Some((line, _)) = hits.next() else { return };
        if hits.next().is_some() {
            return;
        }
        let source = site(spec, line, "OpenAPI route");
        let verb = self.method.to_ascii_uppercase();
        let uri = &self.uri;
        if let Some(responses) = op["responses"].as_object()
            && !responses.contains_key("default")
            && !responses.contains_key("2XX")
            && let Some((code, _)) = self.status()
        {
            let success = responses
                .keys()
                .filter(|k| re!(r"^2[0-9]{2}$").is_match(k))
                .collect::<Vec<_>>();
            if let [stated] = success.as_slice()
                && responses[*stated].is_object()
            {
                self.documented(
                    a,
                    "openapi-success-status",
                    &format!("{verb} {uri}"),
                    source.clone(),
                    stated,
                    code,
                );
            }
        }
        let Some(params) = op["parameters"].as_array() else {
            return;
        };
        if !self.single()
            || params
                .iter()
                .any(|p| !p.is_object() || p.get("$ref").is_some())
            || self.f.field("parameters").walk().any(|n| {
                matches!(
                    n.kind(),
                    "list_splat_pattern" | "dictionary_splat_pattern" | "positional_separator"
                )
            })
            || self.dec.keywords().any(|k| {
                !matches!(
                    k.name(),
                    "summary" | "description" | "tags" | "response_model" | "status_code"
                )
            })
        {
            return;
        }
        for arg in self.f.params() {
            let key = arg.name;
            if !re!(r"^(str|int|bool|float)(?:\s*\|\s*None)?$").is_match(arg.ty.text())
                || uri.contains(&format!("{{{key}}}"))
            {
                continue;
            }
            let required = !arg.default.some();
            if !required
                && !matches!(
                    arg.default.kind(),
                    "string" | "true" | "false" | "integer" | "float" | "none"
                )
            {
                continue;
            }
            let mut matching = params
                .iter()
                .filter(|p| p["in"] == "query" && p["name"] == key);
            let Some(stated) = matching.next().and_then(|p| p["required"].as_bool()) else {
                continue;
            };
            if matching.next().is_some() {
                continue;
            }
            let subject = format!("{verb} {uri} / {key}");
            let refs = vec![
                source.clone(),
                site(self.file, self.dec.line(), "route"),
                site(
                    self.file,
                    if required {
                        arg.line
                    } else {
                        arg.default.line()
                    },
                    "handler parameter",
                ),
            ];
            compare(
                a,
                "openapi-query-required",
                &subject,
                stated == required,
                format!(
                    "{subject} has required={} in OpenAPI. The FastAPI signature makes it {}. Check middleware and deployment scope.",
                    Scalar::Bool(stated).repr(),
                    if required { "required" } else { "optional" }
                ),
                refs,
                Some(self.file),
            );
        }
    }
}
/// Index literal routes and retain the application line only for a self-contained table.
fn handlers<'a>(m: &Module<'a>) -> (Vec<Route<'a>>, Option<usize>) {
    let constructors = m
        .tree
        .children()
        .filter(|n| n.is("import_from_statement") && n.field("module_name").text() == "fastapi")
        .flat_map(bindings::aliases)
        .filter(|(sym, key)| *sym == "FastAPI" && m.names.get(*key) == Some(&1))
        .map(|(_, key)| key)
        .collect::<Set<_>>();
    let apps = m
        .tree
        .children()
        .filter(|n| {
            n.is("assignment")
                && !n.field("type").some()
                && m.names.get(n.field("left").id()) == Some(&1)
                && constructors.contains(n.field("right").func().id())
                && n.field("right").arguments().children().next().is_none()
        })
        .map(|n| (n.field("left").id(), n.line()))
        .collect::<Map<_, _>>();
    let mut routes = vec![];
    for f in m
        .tree
        .children()
        .map(N::definition)
        .filter(|n| n.is("function_definition"))
    {
        for dec in f.decorators() {
            if apps.contains_key(dec.receiver().id())
                && let [arg] = *dec.args().as_slice()
                && let Some(uri) = arg.string()
            {
                routes.push(Route {
                    file: m.path,
                    f,
                    dec,
                    uri,
                    method: dec.method().into(),
                });
            }
        }
    }
    let standalone = if apps.len() == 1
        && m.tree
            .walk()
            .filter(|n| constructors.contains(n.func().id()))
            .count()
            == 1
        && routes.iter().all(|r| {
            r.standard()
                && r.single()
                && re!(r"^/[A-Za-z0-9_./~-]*$").is_match(&r.uri)
                && !r.dec.keywords().any(|k| k.name().is_empty())
        })
        && m.tree.walk().filter(|n| apps.contains_key(n.id())).count() == 1 + routes.len()
    {
        apps.values().next().copied()
    } else {
        None
    };
    (routes, standalone)
}
/// Compare sibling HTTP examples with the method and declared success status.
fn requests(a: &mut Audit, doc: &Path, data: &str, routes: &[&Route]) {
    for (line, raw, shell) in contents(data, false, false) {
        let cmds = if shell {
            vec![raw]
        } else {
            re!(r"\x60([^\x60]+)\x60")
                .captures_iter(raw)
                .filter_map(|c| {
                    let hit = c.get(0)?;
                    (!raw[..hit.start()].ends_with('\x60') && !raw[hit.end()..].starts_with('\x60'))
                        .then(|| c.get(1).unwrap().as_str())
                })
                .collect()
        };
        for cmd in cmds {
            let Some(c) = re!(r"^(GET|POST|PUT|PATCH|DELETE) (/[A-Za-z0-9_./~-]*)(?: (?:->|→) (2[0-9]{2}))?$")
                .captures(cmd)
                .or_else(|| re!(r"^curl (?:-X |--request )(GET|POST|PUT|PATCH|DELETE) https?://(?:localhost|127\.0\.0\.1)(?::[0-9]{1,5})?(/[A-Za-z0-9_./~-]*)$").captures(cmd))
            else {
                continue;
            };
            let mut candidates = routes.iter().filter(|r| r.uri == c[2] && r.standard());
            let Some(r) = candidates.next() else { continue };
            if candidates.next().is_some() || !r.single() {
                continue;
            }
            let verb = r.method.to_uppercase();
            let source = site(doc, line, "documented request");
            r.documented(a, "guide-http-method", &r.uri, source.clone(), &c[1], &verb);
            if c[1] == verb
                && let Some(code) = c.get(3)
                && let Some((actual, _)) = r.status()
            {
                r.documented(
                    a,
                    "guide-http-status",
                    &format!("{verb} {}", r.uri),
                    source,
                    code.as_str(),
                    actual,
                );
            }
        }
    }
}
/// Check both directions of an explicit API reference, skipping partial lists.
fn inventory(a: &mut Audit, doc: &Path, data: &str, source: &Path, row: usize, routes: &[&Route]) {
    let lines = reference_section(
        data,
        re!(r"(?i)^(?:(?:REST |HTTP )?API(?: reference| endpoints| routes)?|Endpoints|Routes)$"),
    );
    if lines.iter().any(|(_, s)| {
        re!(r"(?i)\b(?:partial|selected|examples?|some of|subset)\b|…|\.\.\.").is_match(s)
    }) {
        return;
    }
    let mut listed = Map::new();
    let mut first = None;
    for (line, s) in lines {
        for c in re!(r"\b(GET|POST|PUT|PATCH|DELETE)(?: +| *\x60? *\| *\x60?)(/[A-Za-z0-9_./~-]*)(?:[\x60\s|,]|$)").captures_iter(s) {
            first.get_or_insert(line);
            listed.entry((c[1].to_string(), c[2].to_string())).or_insert(line);
        }
    }
    let Some(first) = first else { return };
    for ((verb, uri), line) in &listed {
        a.count("guide-http-path");
        if routes.iter().all(|r| r.uri != *uri)
            && !matches!(
                uri.as_str(),
                "/docs" | "/openapi.json" | "/redoc" | "/docs/oauth2-redirect"
            )
        {
            a.finding(
                "guide-http-path",
                format!("{verb} {uri}"),
                format!(
                    "No local route for {uri} in {}. Check mounts, generated routes and versions.",
                    source.display()
                ),
                vec![
                    site(doc, *line, "documented request"),
                    site(source, row, "FastAPI application"),
                ],
                "review",
                None,
                None,
            );
        }
    }
    for r in routes.iter().filter(|r| r.public()) {
        a.count("http-route-undocumented");
        let verb = r.method.to_uppercase();
        let uri = &r.uri;
        if listed.contains_key(&(verb.clone(), uri.clone()))
            || listed.keys().any(|(_, u)| u == uri)
                && routes.iter().filter(|other| other.uri == *uri).count() == 1
        {
            continue;
        }
        let scope = format!("({}, {})", py_path(source), py_path(doc));
        a.finding(
            "http-route-undocumented",
            format!("{verb} {uri}"),
            format!("{verb} {uri} is absent from the API list in {}. Verify whether this endpoint is public.", doc.display()),
            vec![site(r.file, r.dec.line(), "route"), site(doc, first, "documented request")],
            "review",
            Some(Path::new(&scope)),
            None,
        );
    }
}
pub(super) fn check(repo: &Repo, modules: &Map<&Path, Module>, a: &mut Audit) {
    let mut apps: Map<_, Vec<_>> = Map::new();
    let mut routes: Map<_, Vec<_>> = Map::new();
    for m in modules
        .values()
        .filter(|m| !m.test && m.source.contains("fastapi") && !m.names.contains_key("*"))
    {
        let (handlers, line) = handlers(m);
        let folder = m.path.parent().unwrap();
        apps.entry(folder).or_default().push((m.path, line));
        routes.entry(folder).or_default().extend(handlers);
    }
    for (folder, all) in routes {
        let mut unique = Map::new();
        for r in &all {
            *unique.entry((&r.uri, &r.method)).or_insert(0usize) += 1;
        }
        let local = all.iter().collect::<Vec<_>>();
        let docs = repo
            .files
            .iter()
            .filter(|(p, _)| p.parent() == Some(folder) && p.extension().is_some_and(|e| e == "md"))
            .collect::<Vec<_>>();
        for (doc, data) in &docs {
            requests(a, doc, data, &local);
        }
        let spec = folder.join("openapi.json");
        if !all.is_empty()
            && repo.in_scope(&spec)
            && repo.root.join(&spec).is_file()
            && let Some(data) = repo.read(&spec, a)
        {
            if let Some(obj) = unique_json(&data) {
                for r in all.iter().filter(|r| {
                    unique[&(&r.uri, &r.method)] == 1
                        && matches!(
                            r.method.as_str(),
                            "get" | "post" | "put" | "delete" | "patch" | "head" | "options"
                        )
                }) {
                    r.openapi(a, &spec, &data, &obj);
                }
            } else {
                a.errors
                    .push(json!({"path":spec,"error":"invalid or ambiguous OpenAPI JSON"}));
            }
        }
        if a.errors.is_empty()
            && let [(source, Some(row))] = apps[folder].as_slice()
            && unique.values().all(|&n| n == 1)
        {
            for (doc, data) in docs {
                inventory(a, doc, data, source, *row, &local);
            }
        }
    }
}
#[test]
fn mounts_prevent_coverage() {
    let src = "from fastapi import FastAPI\napp=FastAPI()\napp.mount('/x',other)";
    let tree = parse(Path::new("app.py"), src).unwrap();
    let m = Module::new(Path::new("app.py"), src, tree.root_node());
    assert!(handlers(&m).1.is_none());
}
