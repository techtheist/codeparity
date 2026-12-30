//! Resolve explicit local paths. Prefer corroborated instruction and export evidence over a generic miss.
use super::*;
pub(super) fn local(dir: &Path, raw: &str) -> Option<PathBuf> {
    if raw.chars().count() > 512 || !re!(r"^[\w ./+-]+$").is_match(raw) || raw.starts_with('/') {
        return None;
    }
    let mut p = dir.to_owned();
    let mut added = false;
    for part in Path::new(raw) {
        let part = part.to_str()?;
        if part == "." {
            continue;
        }
        if part == ".." && !added && p.pop() {
            continue;
        }
        if part.starts_with('.')
            || matches!(
                part,
                "target"
                    | "node_modules"
                    | "vendor"
                    | "build"
                    | "dist"
                    | "data"
                    | "generated"
                    | "__pycache__"
                    | "venv"
            )
        {
            return None;
        }
        added = true;
        p.push(part);
    }
    added.then_some(p)
}
pub(super) fn prior(repo: &Repo, path: &Path, refs: &mut Vec<Value>) {
    let Some(base) = &repo.old else { return };
    let dest = if changed(repo, path) {
        Some(path_str(path))
    } else {
        repo.scope["previous_paths"].as_object().and_then(|o| {
            o.iter()
                .find(|(_, s)| **s == path_str(path))
                .map(|(k, _)| k.as_str())
        })
    };
    if let Some(dest) = dest
        && base.join(path).is_file()
    {
        let mut r = site(path, 1, "previous target");
        r["revision"] = repo.scope["base"].clone();
        r["path_at_head"] = json!(dest);
        refs.push(r);
    }
}
pub(super) fn code() -> &'static regex::Regex {
    re!(r"`([^`]{1,512})`")
}
fn inspect(repo: &Repo, a: &mut Audit, doc: &Path, row: usize, raw: &str, inline: bool) {
    let Some(target) = local(parent(doc), raw) else {
        return;
    };
    let mut found = state(repo, &target);
    if inline
        && found == Some(false)
        && parent(doc) != Path::new("")
        && let Some(other) = local(Path::new(""), raw)
    {
        found = state(repo, &other);
    }
    let Some(found) = found else { return };
    let rule = if inline {
        "doc-path-missing"
    } else {
        "doc-link-missing"
    };
    a.count(rule);
    if found {
        return;
    }
    let mut refs = vec![site(doc, row, "local reference")];
    prior(repo, &target, &mut refs);
    if inline
        && let Some(specific) = a.items.values_mut().find(|item| {
            matches!(
                item["rule"].as_str(),
                Some("python-export-path" | "script-export-path")
            ) && item["evidence"][0]["path"] == path_str(doc)
                && item["evidence"][0]["line"] == row
                && item["subject"] == raw
        })
    {
        specific["evidence"]
            .as_array_mut()
            .unwrap()
            .extend(refs.into_iter().skip(1));
        return;
    }
    review(
        a,
        rule,
        path_str(&target),
        format!(
            "Could not resolve {raw} from {}. Check the working directory, generated files and intended revision.",
            doc.display()
        ),
        refs,
        None,
    );
}
fn illustrative(prose: &str) -> bool {
    re!(r"(?i)\b(?:creat(?:e|ed|ing)|generate\w*|output\w*|write\w*|written|save\w*|copy|mkdir|touch|install\w*|download\w*|sample|example|placeholder|optional|template|artifact\w*|outside the (?:repo|repository)|supply|external|git[- ]ignored)\b|https?://|\be\.g\.").is_match(prose)
}

pub(super) fn check(repo: &Repo, a: &mut Audit) {
    instructions(repo, a);
    exports(repo, a);
    let covered: HashSet<_> = a
        .items
        .values()
        .filter(|i| {
            matches!(
                i["rule"].as_str(),
                Some("instruction-step" | "instruction-test-path")
            )
        })
        .flat_map(|i| i["evidence"].as_array().unwrap())
        .map(|r| {
            (
                r["path"].as_str().unwrap().to_owned(),
                r["line"].as_u64().unwrap() as usize,
            )
        })
        .collect();
    let links = re!(r#"\[[^\]\n]{0,250}\]\(\s*(?:<([^<>]+)>|([^\s()<>]+))(?:\s+"[^"]*")?\s*\)"#);
    for (doc, data) in docs(repo) {
        for (row, raw, shell) in contents(data, false, true) {
            if shell || raw.len() > 4096 || !raw.contains(['(', '`']) {
                continue;
            }
            let stripped = code().replace_all(raw, "x");
            for m in links.captures_iter(&stripped) {
                if stripped[..m.get(0).unwrap().start()].ends_with('\\') {
                    continue;
                }
                let dest = m
                    .get(1)
                    .or_else(|| m.get(2))
                    .unwrap()
                    .as_str()
                    .split(['?', '#'])
                    .next()
                    .unwrap();
                let target = percent_encoding::percent_decode_str(dest).decode_utf8_lossy();
                let p = Path::new(target.as_ref());
                if target.ends_with('/')
                    || !ext(p).is_empty()
                    || matches!(name(p), "Makefile" | "Dockerfile" | "LICENSE")
                {
                    inspect(repo, a, doc, row, &target, false);
                }
            }
            let plain = code().replace_all(raw, "");
            if covered.contains(&(path_str(doc).to_owned(), row)) || illustrative(&plain) {
                continue;
            }
            let stripped = links.replace_all(raw, "");
            for m in code().captures_iter(&stripped) {
                let span = m.get(0).unwrap();
                if stripped[..span.start()].ends_with('`')
                    || stripped[span.end()..].starts_with('`')
                {
                    continue;
                }
                let v = &m[1];
                if !re!(r"^(?:\.\.?/)?(?:[\w-][\w.-]*/)+(?:(?:[\w-][\w.-]*\.[a-zA-Z0-9]{1,12})|(?:Makefile|Dockerfile))?$").is_match(v)||re!(r"\.[A-Z][a-z]+[A-Z]\w*$").is_match(v){continue}
                if !v.starts_with("./")
                    && !v.starts_with("../")
                    && !re!(r"(?i)\b(?:see|open|read|edit|inspect|directory|folder|file)\b")
                        .is_match(&plain)
                {
                    let dir = parent(Path::new(v));
                    if dir == Path::new("")
                        || ![parent(doc), Path::new("")]
                            .iter()
                            .any(|p| state(repo, &p.join(dir)) == Some(true))
                    {
                        continue;
                    }
                }
                inspect(repo, a, doc, row, v, true);
            }
        }
    }
}
fn instructions(repo: &Repo, a: &mut Audit) {
    let mut inputs: Vec<_> = docs(repo).filter(|(p, _)| instruction(p)).collect();
    let makefiles: BTreeSet<_> = inputs
        .iter()
        .map(|(p, _)| base(p).join("Makefile"))
        .collect();
    for p in &makefiles {
        if let Some(s) = repo.auxiliary.get(p) {
            inputs.push((p, s));
        }
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (doc, data) in inputs {
        let dir = base(doc);
        let mut heading = String::new();
        for (i, line) in numbered(data) {
            if line.starts_with('#') {
                heading = line.trim_start_matches(['#', ' ']).trim().to_lowercase();
            }
            if historical(&heading) || historical(&re!(r"`[^`]*`").replace_all(line, "")) {
                continue;
            }
            if instruction(doc)
                && !heading.is_empty()
                && let Some(m) =
                    re!(r"^\s*(?:\d+[.)]|[-*+])\s+`(?:\./)?([\w-]+(?:/[\w-][\w.-]*)+)`")
                        .captures(line)
            {
                let path = Path::new(&m[1]);
                groups
                    .entry((
                        "instruction-step",
                        dir,
                        heading.clone(),
                        name(parent(path)).to_string(),
                        name(path).to_string(),
                    ))
                    .or_default()
                    .push((doc, i, dir.join(path)));
            }
            for m in re!(r"(?:^|\s|`)(pytest|py\.test|jest|vitest|mocha|node --test|go test|bun test|deno test)\s+([^`|;&]+)").captures_iter(line){
 for arg in m[2].split_whitespace(){
 let arg=arg.strip_prefix("./").unwrap_or(arg);
 if re!(r"^[\w-]+(?:/[\w-][\w.-]*)+/?$").is_match(arg){
 groups.entry(("instruction-test-path",dir,m[1].replace("py.test","pytest"),arg.split('/').next().unwrap().to_owned(),name(Path::new(arg)).to_owned())).or_default().push((doc,i,dir.join(arg.trim_end_matches('/'))));
 }
 }
 }
        }
    }
    for ((rule, ..), items) in groups {
        if items.len() < 2 {
            continue;
        }
        let states: BTreeMap<_, _> = items.iter().map(|(_, _, p)| (p, state(repo, p))).collect();
        if states.values().any(Option::is_none)
            || states.values().filter(|v| **v == Some(true)).count() != 1
        {
            continue;
        }
        for (doc, line, path) in &items {
            if !instruction(doc) || states[path] == Some(true) {
                continue;
            }
            if let Some((p, i, other)) = items
                .iter()
                .find(|(p, _, other)| doc != p && states[other] == Some(true))
            {
                a.count(rule);
                let old = path_str(path);
                review(
                    a,
                    rule,
                    old,
                    format!(
                        "Check {old} against {}. Only the latter resolves in this snapshot. Check working directories and generated paths.",
                        other.display()
                    ),
                    vec![
                        site(doc, *line, "instruction"),
                        site(p, *i, "alternate instruction"),
                    ],
                    None,
                );
            }
        }
    }
}
fn words(stem: &str) -> Vec<&str> {
    let mut out = vec![];
    for m in re!(r"[A-Z]+[a-z]*|[a-z]+|[0-9]+").find_iter(stem) {
        let s = m.as_str();
        let n = s.bytes().take_while(u8::is_ascii_uppercase).count();
        if n > 1 && n < s.len() {
            out.push(&s[..n - 1]);
            out.push(&s[n - 1..]);
        } else {
            out.push(s);
        }
    }
    out
}
fn exports(repo: &Repo, a: &mut Audit) {
    let mut definitions = HashMap::<_, Vec<_>>::new();
    let mut functions = HashMap::<_, Vec<_>>::new();
    let mut aliases = HashMap::<_, Vec<_>>::new();
    let mut scripts = HashMap::<_, Vec<_>>::new();
    let mut imports = HashMap::new();
    for (p, s, root) in sources(repo).filter(|(p, ..)| matches!(ext(p), "py" | "js" | "ts" | "mjs"))
    {
        for mut n in children(root) {
            if n.kind() == "decorated_definition"
                && let Some(d) = field(n, "definition")
            {
                n = d;
            }
            match n.kind() {
                "function_definition" | "class_definition" => {
                    let symbol = value(n, "name", s);
                    definitions.entry((p, symbol)).or_default().push(row(n));
                    if n.kind() == "function_definition"
                        && !name(p).starts_with("test_")
                        && !name(p).ends_with("_test.py")
                        && !text(n, s).starts_with("async ")
                        && let Some(body) = field(n, "body")
                    {
                        let stmts = children(body);
                        if let Some(first) = stmts.first() {
                            let start = if stmts.len() > 1
                                && first.named_child(0).is_some_and(|x| x.kind() == "string")
                            {
                                stmts[1]
                            } else {
                                *first
                            };
                            functions
                                .entry((p, symbol))
                                .or_default()
                                .push((row(start), n.end_position().row + 1));
                        }
                    }
                }
                "import_from_statement" if name(p) == "__init__.py" => {
                    let Some(module) = value(n, "module_name", s)
                        .strip_prefix('.')
                        .filter(|v| !v.starts_with('.') && !v.is_empty())
                    else {
                        continue;
                    };
                    let file = parent(p)
                        .join(module.replace('.', "/"))
                        .with_extension("py");
                    for alias in n.children_by_field_name("name", &mut n.walk()) {
                        let (public, symbol) = if alias.kind() == "aliased_import" {
                            (value(alias, "alias", s), value(alias, "name", s))
                        } else {
                            (text(alias, s), text(alias, s))
                        };
                        if !public.starts_with('_') && public != "*" {
                            aliases
                                .entry((parent(p), public.replace('_', "").to_lowercase()))
                                .or_default()
                                .push((public, file.clone(), symbol, row(alias)));
                        }
                    }
                }
                "export_statement" => {
                    if let Some(decl) = field(n, "declaration")
                        && matches!(decl.kind(), "function_declaration" | "class_declaration")
                        && let Some(id) = field(decl, "name")
                        && text(id, s).eq_ignore_ascii_case(stem(p))
                    {
                        scripts.entry((parent(p), ext(p))).or_default().push((
                            p,
                            text(id, s),
                            row(id),
                        ));
                    }
                }
                "import_statement" if ext(p) != "py" => {
                    let target = value(n, "source", s).trim_matches(['\'', '"']);
                    if !(target.starts_with("./") || target.starts_with("../"))
                        || target.contains('\\')
                    {
                        continue;
                    }
                    if let Some(module) = normalize(parent(p), target) {
                        for item in nodes(n)
                            .into_iter()
                            .filter(|x| x.kind() == "import_specifier")
                        {
                            if let Some(id) = field(item, "name") {
                                imports
                                    .entry((module.clone(), text(id, s)))
                                    .or_insert((p, row(id)));
                            }
                        }
                    }
                }
                _ => (),
            }
        }
    }
    for (doc, data) in docs(repo) {
        let mut headings = BTreeMap::new();
        for (i, line) in numbered(data) {
            if line.starts_with('#') {
                let level = line.len() - line.trim_start_matches('#').len();
                headings.retain(|k, _| *k < level);
                headings.insert(level, line);
            }
            if historical(line) {
                continue;
            }
            if line.contains(".py`") {
                for m in re!(r"`(?:\./)?([\w-]+(?:/[\w-][\w.-]*)+\.py)`").captures_iter(line) {
                    let old = Path::new(&m[1]);
                    if state(repo, old) != Some(false)
                        || state(repo, &parent(doc).join(old)) != Some(false)
                    {
                        continue;
                    }
                    let Some([(public, imp, symbol, loc)]) = aliases
                        .get(&(parent(old), stem(old).replace('_', "").to_lowercase()))
                        .map(Vec::as_slice)
                    else {
                        continue;
                    };
                    let Some(&[decl]) = definitions
                        .get(&(imp.as_path(), *symbol))
                        .map(Vec::as_slice)
                    else {
                        continue;
                    };
                    let rule = "python-export-path";
                    a.count(rule);
                    let subject = path_str(old);
                    review(
                        a,
                        rule,
                        subject,
                        format!(
                            "Check {subject}. This package exports {public} from {}. Verify the intended symbol and any generated compatibility module.",
                            imp.display()
                        ),
                        vec![
                            site(doc, i, "documented path"),
                            site(parent(old).join("__init__.py"), *loc, "package export"),
                            site(imp, decl, "definition"),
                        ],
                        None,
                    );
                }
                let mut paths = re!(r"`((?:[\w-]+/)*[\w-]+\.py)`").captures_iter(line);
                let mut symbols = re!(r"`([A-Za-z_]\w*)(?:\(\))?`").captures_iter(line);
                if let (Some(file), Some(symbol)) = (paths.next(), symbols.next())
                    && paths.next().is_none()
                    && symbols.next().is_none()
                {
                    let options: BTreeSet<_> =
                        [PathBuf::from(&file[1]), parent(doc).join(&file[1])]
                            .into_iter()
                            .filter(|p| repo.files.contains_key(p))
                            .collect();
                    if options.len() == 1 {
                        let p = options.first().unwrap();
                        if let Some(&[(start, end)]) =
                            functions.get(&(p.as_path(), &symbol[1])).map(Vec::as_slice)
                        {
                            a.review_pairs.push((
                                doc.to_owned(),
                                i,
                                p.clone(),
                                start,
                                end,
                                symbol[1].to_owned(),
                            ));
                        }
                    }
                }
            }
            if scripts.is_empty() || !line.contains('`') || headings.values().any(|h| historical(h))
            {
                continue;
            }
            for m in re!(r"`([\w-]+(?:/[\w-][\w.-]*)+\.(?:ts|js|mjs))`").captures_iter(line) {
                let old = Path::new(&m[1]);
                let tokens = words(stem(old));
                if tokens.len() < 4
                    || !headings
                        .values()
                        .any(|s| s.to_lowercase().contains(&stem(old).to_lowercase()))
                {
                    continue;
                }
                let mut options = vec![];
                for dir in parent(doc).ancestors() {
                    if state(repo, &dir.join(old)) != Some(false) {
                        options.clear();
                        break;
                    }
                    for &(imp, symbol, loc) in scripts
                        .get(&(dir.join(parent(old)).as_path(), ext(old)))
                        .into_iter()
                        .flatten()
                    {
                        let other = words(stem(imp));
                        if tokens.len() == other.len()
                            && tokens[0] == other[0]
                            && tokens.iter().zip(&other).filter(|(x, y)| x != y).count() == 1
                            && let Some(&(consumer, used)) =
                                imports.get(&(imp.with_extension(""), symbol))
                        {
                            options.push((imp, symbol, loc, consumer, used));
                        }
                    }
                }
                if let &[(imp, symbol, loc, consumer, used)] = options.as_slice() {
                    let rule = "script-export-path";
                    a.count(rule);
                    let subject = path_str(old);
                    review(
                        a,
                        rule,
                        subject,
                        format!(
                            "Check {subject}. A nearby module {} exports {symbol}, also imported by a consumer. Verify the intended API.",
                            imp.display()
                        ),
                        vec![
                            site(doc, i, "documented path"),
                            site(imp, loc, "export"),
                            site(consumer, used, "named import"),
                        ],
                        None,
                    );
                }
            }
        }
    }
}
#[test]
fn boundaries() {
    assert!(local(Path::new("docs"), "../../ignored.md").is_none());
    assert!(local(Path::new("docs"), "../.env").is_none());
    assert_eq!(
        local(Path::new("docs"), "../README.md"),
        Some("README.md".into())
    );
}
