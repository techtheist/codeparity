//! Compare tagged SDK examples with explicit local JavaScript/TypeScript exports.
//! No evaluation, package installation, overload resolution or re-export guesses.
use super::*;

#[derive(Default)]
struct Export<'a> {
    line: usize,
    kind: &'static str,
    signature: Option<(usize, Vec<&'a str>)>,
}
fn signature(n: N<'_>) -> Option<(usize, Vec<&str>)> {
    let mut types = vec![];
    let mut required = 0;
    for p in n.f("parameters")?.code() {
        if p.f("pattern")?.kind() != "identifier" {
            return None;
        }
        if p.kind() == "required_parameter" && p.f("value").is_none() {
            required = types.len() + 1;
        }
        let ty = p.field("type").trim_start_matches([':', ' ']).trim();
        if ty.contains("void") {
            return None;
        }
        types.push(ty);
    }
    Some((required, types))
}
fn token(n: N, k: &str) -> bool {
    n.all().iter().any(|c| c.kind() == k)
}
type Exports<'a> = Vec<(&'a str, Export<'a>)>;
fn exports(root: N<'_>) -> Option<Exports<'_>> {
    let mut exports = vec![];
    let mut names = HashSet::new();
    for stmt in root.code().filter(|n| n.kind() == "export_statement") {
        let before = exports.len();
        if let Some(decl) = stmt.f("declaration").or_else(|| stmt.f("value")) {
            if matches!(decl.kind(), "lexical_declaration" | "variable_declaration") {
                for item in decl.code() {
                    let name = item.f("name")?;
                    if name.kind() != "identifier" {
                        return None;
                    }
                    let mut entry = Export {
                        line: name.row(),
                        ..Default::default()
                    };
                    if let Some(value) = item.f("value").filter(|v| v.kind() == "arrow_function")
                        && item.f("type").is_none()
                        && token(decl, "const")
                    {
                        entry.kind = "arrow";
                        entry.signature = signature(value);
                    }
                    exports.push((name.s(), entry));
                }
            } else {
                let name = if token(stmt, "default") {
                    "default"
                } else {
                    decl.field("name")
                };
                let mut entry = Export {
                    line: decl.row(),
                    ..Default::default()
                };
                match decl.kind() {
                    "function_declaration" | "function_expression" | "arrow_function" => {
                        entry.kind = if decl.kind() == "arrow_function" {
                            "arrow"
                        } else {
                            "function"
                        };
                        entry.signature = signature(decl);
                    }
                    "class_declaration" | "class" => {
                        entry.kind = "class";
                        let mut constructors = decl
                            .f("body")?
                            .code()
                            .filter(|c| c.field("name") == "constructor" && !token(*c, "static"));
                        if let Some(c) = constructors.next()
                            && constructors.next().is_none()
                        {
                            entry.signature = signature(c);
                        }
                    }
                    _ => {}
                }
                exports.push((name, entry));
            }
        } else {
            for spec in stmt.code().find(|c| c.kind() == "export_clause")?.code() {
                let name = spec.f("alias").or_else(|| spec.f("name"))?;
                exports.push((
                    name.s(),
                    Export {
                        line: spec.row(),
                        ..Default::default()
                    },
                ));
            }
        }
        if before == exports.len()
            || exports[before..]
                .iter()
                .any(|(name, _)| !re!(r"^[\w$]+$").is_match(name) || !names.insert(*name))
        {
            return None;
        }
    }
    (!exports.is_empty()).then_some(exports)
}
fn imports(root: N<'_>) -> Vec<(&str, &str, &str, usize)> {
    let mut out = vec![];
    for n in root
        .code()
        .filter(|n| n.kind() == "import_statement" && !token(*n, "type"))
    {
        let src = n.field("source").trim_matches(['\'', '"']);
        for group in n
            .code()
            .filter(|c| c.kind() == "import_clause")
            .flat_map(N::code)
        {
            match group.kind() {
                "identifier" => out.push((src, "default", group.s(), group.row())),
                "namespace_import" => {
                    if let Some(v) = group.code().last() {
                        out.push(("", "", v.s(), group.row()));
                    }
                }
                "named_imports" => {
                    for spec in group.code().filter(|c| !token(*c, "type")) {
                        let name = spec.field("name");
                        let local = spec.f("alias").map_or(name, N::s);
                        out.push((src, name, local, spec.row()));
                    }
                }
                _ => {}
            }
        }
    }
    out
}
fn calls(root: N<'_>) -> Vec<(&str, usize, bool, Vec<N<'_>>)> {
    let mut out = vec![];
    for n in root.code() {
        let values = match n.kind() {
            "expression_statement" => n.code().collect::<Vec<_>>(),
            "lexical_declaration" | "variable_declaration" => {
                n.code().filter_map(|v| v.f("value")).collect()
            }
            _ => continue,
        };
        for mut call in values {
            if let Some(inner) = call
                .code()
                .next()
                .filter(|_| call.kind() == "await_expression")
            {
                call = inner;
            }
            let new = call.kind() == "new_expression";
            if !new && call.kind() != "call_expression" {
                continue;
            }
            if let Some(name) = call
                .f(if new { "constructor" } else { "function" })
                .filter(|f| f.kind() == "identifier")
                && let Some(args) = call.f("arguments").filter(|a| a.kind() == "arguments")
            {
                out.push((name.s(), call.row(), new, args.code().collect()));
            }
        }
    }
    out
}
fn check_call(
    a: &mut Audit,
    subject: &str,
    refs: Vec<Value>,
    target: &Export,
    typed: bool,
    new: bool,
    args: &[N],
) {
    if matches!(target.kind, "class" | "arrow") {
        let problem = match (target.kind, new) {
            ("class", false) => Some(format!(
                "{subject} is declared as a class but called without new."
            )),
            ("arrow", true) => Some(format!(
                "{subject} is an arrow function used as a constructor."
            )),
            _ => None,
        };
        let stop = problem.is_some();
        compare(a, "sdk-call-kind", subject, refs.clone(), problem);
        if stop {
            return;
        }
    }
    if !typed || args.iter().any(|a| a.kind() == "spread_element") {
        return;
    }
    let Some((low, types)) = &target.signature else {
        return;
    };
    let high = types.len();
    let count = args.len();
    if !(*low..=high).contains(&count) {
        let expected = if *low == high {
            low.to_string()
        } else {
            format!("{low} to {high}")
        };
        compare(
            a,
            "sdk-call-arity",
            subject,
            refs,
            Some(format!(
                "{subject} takes {expected} arguments. The example supplies {count}."
            )),
        );
        return;
    }
    compare(a, "sdk-call-arity", subject, refs.clone(), None);
    for (i, (arg, ty)) in args.iter().zip(types).enumerate() {
        let actual = match arg.kind() {
            "true" | "false" => "boolean",
            "string" => "string",
            "number" => "number",
            _ => continue,
        };
        if matches!(*ty, "string" | "boolean" | "number") && !arg.s().ends_with('n') {
            let i = i + 1;
            compare(
                a,
                "sdk-argument-type",
                &format!("{subject}/{i}"),
                refs.clone(),
                (*ty != actual).then(|| {
                    format!("{subject} argument {i} expects {ty}. The example passes {actual}.")
                }),
            );
        }
    }
}
fn resolve(repo: &Repo, doc: &Path, source: &str) -> Option<(PathBuf, Option<Value>)> {
    let (base, source, manifest) = if source.starts_with("./") || source.starts_with("../") {
        (folder(doc), source, None)
    } else {
        let mut matches = repo
            .packages
            .iter()
            .filter(|(_, pkg)| pkg["name"] == source);
        let (path, pkg) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let (key, marker) = if pkg.get("exports").is_some() {
            ("exports", re!(r#""exports"\s*:"#))
        } else {
            ("main", re!(r#""main"\s*:"#))
        };
        let entry = &pkg[key];
        let source = entry.as_str().or_else(|| entry["."].as_str())?;
        if Path::new(source)
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        {
            return None;
        }
        let text = &repo.auxiliary[path];
        let row = marker
            .find(text)
            .map_or(1, |m| 1 + text[..m.start()].matches('\n').count());
        (
            folder(path),
            source,
            Some(site(path, row, "package entry manifest")),
        )
    };
    if source.chars().count() > 240 || !re!(r"^[\w./@-]+$").is_match(source) {
        return None;
    }
    let mut path = base.to_owned();
    for part in Path::new(source).components() {
        match part {
            std::path::Component::Normal(v) => path.push(v),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir if path.pop() => {}
            _ => return None,
        }
    }
    path.file_name()?;
    let candidates = match ext(&path) {
        "js" => vec![path.with_extension("ts"), path],
        "" => ["ts", "js", "mjs"]
            .into_iter()
            .flat_map(|s| [path.with_extension(s), path.join("index").with_extension(s)])
            .collect(),
        _ => vec![path],
    };
    let mut found = candidates
        .into_iter()
        .filter(|p| repo.files.contains_key(p));
    let p = found.next()?;
    found.next().is_none().then_some((p, manifest))
}

fn blocks(src: &str) -> Vec<(usize, bool, String)> {
    let mut out = vec![];
    let mut fence = None;
    let mut excluded = 0;
    let lines: Vec<_> = src.lines().collect();
    for (i, &line) in lines.iter().enumerate() {
        let marker = re!(r"^ {0,3}(`{3,}|~{3,})").captures(line);
        if let Some((start, open, lang)) = fence {
            if let Some(m) = marker
                && m[1].starts_with(open)
                && line[m[0].len()..].trim().is_empty()
            {
                if let Some(typed) = lang
                    && i - start <= 250
                {
                    let code = lines[start..i].join("\n");
                    if code.contains("import")
                        && code.chars().count() <= 16384
                        && !code.contains("@ts-")
                    {
                        out.push((start, typed, code));
                    }
                }
                fence = None;
            }
        } else if let Some(m) = marker {
            let lang = match line[m[0].len()..].trim().to_lowercase().as_str() {
                "ts" | "typescript" => Some(true),
                "js" | "javascript" => Some(false),
                _ => None,
            };
            fence = Some((
                i + 1,
                m.get(1).unwrap().as_str(),
                if excluded > 0 { None } else { lang },
            ));
        } else if line.starts_with('#') {
            let depth = line.len() - line.trim_start_matches('#').len();
            if depth <= excluded {
                excluded = 0;
            }
            if excluded == 0
                && (historical(line)
                    || re!(
                        r"(?i)\b(?:incorrect|invalid|broken|before|anti-pattern|do not use|avoid)\b"
                    )
                    .is_match(line))
            {
                excluded = depth;
            }
        }
    }
    out
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let snippets = repo
        .files
        .iter()
        .filter(|(p, s)| ext(p) == "md" && s.contains("import"))
        .flat_map(|(path, s)| blocks(s).into_iter().map(move |b| (path, b)))
        .collect::<Vec<_>>();
    if snippets.is_empty() {
        return;
    }
    let modules: HashMap<_, _> = roots(repo)
        .filter(|(path, n)| {
            !n.0.has_error()
                && matches!(ext(path), "js" | "mjs" | "ts")
                && !path.to_string_lossy().ends_with(".d.ts")
        })
        .filter_map(|(path, n)| Some((path, exports(n)?)))
        .collect();
    if modules.is_empty() {
        return;
    }
    let has_ts = repo.files.keys().any(|p| ext(p) == "ts");
    let has_js = repo.files.keys().any(|p| matches!(ext(p), "js" | "mjs"));
    for (doc, (offset, ts, code)) in snippets {
        let grammar = if has_ts && (ts || !has_js) {
            "snippet.ts"
        } else {
            "snippet.js"
        };
        let Some(tree) = parse(Path::new(grammar), &code).filter(|t| !t.root_node().has_error())
        else {
            continue;
        };
        let root = N(tree.root_node(), &code);
        let bindings = imports(root);
        let calls = calls(root);
        let mut seen = HashSet::new();
        let mut repeated = HashSet::new();
        for (_, _, local, _) in &bindings {
            if !seen.insert(*local) {
                repeated.insert(*local);
            }
        }
        for (source, name, local, line) in bindings {
            if repeated.contains(local) || !re!(r"^[\w$]+$").is_match(name) {
                continue;
            }
            let Some((path, manifest)) = resolve(repo, doc, source) else {
                continue;
            };
            let Some(exports) = modules.get(path.as_path()) else {
                continue;
            };
            let subject = format!("{}#{name}", path.display());
            let mut refs = vec![site(doc, offset + line, "example import")];
            refs.extend(manifest);
            if let Some((_, target)) = exports.iter().find(|(k, _)| *k == name) {
                refs.push(site(&path, target.line, "export"));
                compare(a, "sdk-import", &subject, refs.clone(), None);
                for (_, row, new, args) in calls.iter().filter(|(k, _, _, _)| *k == local) {
                    let mut evidence = vec![site(doc, offset + row, "example call")];
                    evidence.extend(refs.clone());
                    check_call(
                        a,
                        &subject,
                        evidence,
                        target,
                        ts && ext(&path) == "ts",
                        *new,
                        args,
                    );
                }
            } else {
                refs.push(site(&path, exports[0].1.line, "module exports"));
                compare(
                    a,
                    "sdk-import",
                    &subject,
                    refs,
                    Some(format!(
                        "Example imports {name} from {source}. Check the entry point and version. No explicit {name} export was found in {}.",
                        path.display()
                    )),
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_and_current() {
        let blocks = blocks(
            "## Obsolete\n~~~ts\nimport bad\n~~~\n# Current\n```js\nimport ok\n```\n```ts\nimport unfinished\n",
        );
        assert_eq!(blocks, vec![(6, false, "import ok".into())]);
    }
}
