//! Code-first coverage. Keep direct links, ignored tests, indirect hints and similarity suggestions separate.
use super::*;
const ROLES: &[(&str, &str)] = &[
    (
        "interface",
        "adapter api callback cli commands controller endpoint gateway handler http middleware parser resource route router servlet webhook",
    ),
    (
        "tests",
        "fixtures integrationtests spec specs test testcase testing tests unittest",
    ),
    (
        "configuration",
        "config configuration defaults env environment flags options parameters preferences properties settings",
    ),
    (
        "reporting",
        "display exporter format formatter output printer render renderer report reporter reporters reporting serialize summary writer",
    ),
    (
        "storage",
        "archive bucket cache dao database datastore db disk filesystem persistence postgres redis repository sqlite storage store",
    ),
    (
        "validation",
        "assert check constraint constraints ensure guard precondition sanity validate validation validator validators verifier verify",
    ),
    (
        "events",
        "broadcast consumer emitter event events listener notification notify observer publish publisher signal subscriber subscription",
    ),
    (
        "model",
        "document domain dto entity metadata model models payload record request response schema struct type types valueobject",
    ),
    (
        "rules",
        "classifier classify criteria decision eligibility evaluate evaluator filter match matcher policies policy predicate rule rules",
    ),
    (
        "search",
        "embed embedding find index lookup nearest query rag rank ranking relevance rerank retrieval retrieve search similarity vector",
    ),
    (
        "processing",
        "aggregate analyze compute convert decode detection detectors extract ingest normalize parse processing scanner scanning tokenize transform",
    ),
    (
        "orchestration",
        "coordinate coordinator dispatch dispatchers execute executor orchestration orchestrator pipeline processor runner schedule scheduler workflow",
    ),
    (
        "lifecycle",
        "bootstrap close dispose init initialize shutdown startup teardown",
    ),
    (
        "resilience",
        "backoff circuit deadline delay fallback retry throttle timeout",
    ),
    (
        "concurrency",
        "lock mutex parallel pool semaphore task thread worker",
    ),
    (
        "pagination",
        "batch chunk cursor limit offset page paginate pagination",
    ),
    (
        "scheduling",
        "cron dequeue enqueue interval job queue timer",
    ),
    (
        "transport",
        "channel client connection grpc rpc socket stream websocket",
    ),
    (
        "serialization",
        "codec deserialize encode json marshal unmarshal xml yaml",
    ),
    (
        "migration",
        "downgrade migrate revision rollback upgrade versioning",
    ),
    (
        "localization",
        "i18n language locale timezone translate translation",
    ),
    (
        "observability",
        "diagnostics histogram logger metrics monitor telemetry trace tracing",
    ),
    (
        "transformation",
        "canonicalize conversion converter map mapping normalize transform",
    ),
    (
        "deduplication",
        "dedup deduplicate distinct duplicate idempotent unique",
    ),
];
fn words(s: &str) -> HashSet<String> {
    rank::plain(s)
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn category(m: &Method, published: &[&str], entry: bool) -> Value {
    let p = Path::new(&m.file);
    let parent = p.parent().unwrap_or(Path::new(""));
    let dirs = parent
        .iter()
        .map(|x| x.to_string_lossy().to_lowercase())
        .filter(|x| {
            matches!(
                x.as_str(),
                "examples"
                    | "example"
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
            )
        })
        .collect::<BTreeSet<_>>();
    let path = p.with_extension("");
    let parts = path.iter().filter_map(|x| x.to_str()).collect::<Vec<_>>();
    let location = words(&parts[parts.len().saturating_sub(3)..].join(" "));
    let name = words(&m.name);
    let calls = words(&m.syntax_calls.iter().cloned().collect::<Vec<_>>().join(" "));
    let (score, mut role, cues) = ROLES
        .iter()
        .map(|&(role, terms)| {
            let mut score = 0;
            let mut cues = BTreeSet::new();
            for word in terms.split_whitespace() {
                for (weight, pool) in [(2, &location), (3, &name), (1, &calls)] {
                    if pool.contains(word) {
                        score += weight;
                        cues.insert(word);
                    }
                }
            }
            (score, role, cues)
        })
        .max()
        .unwrap();
    if score == 0 {
        role = "other";
    }
    if entry {
        role = "interface";
    }
    let component = match parent
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
    {
        "" | "src" | "lib" | "main" | "java" | "python" => index::stem(&m.file),
        dir => dir,
    };
    let support = (!dirs.is_empty() || role == "tests") && published.is_empty();
    json!({
        "component": component,
        "scope": if support{"support"}else{"product_candidate"},
        "published_commands": published,
        "role": role,
        "signals": cues,
        "scope_paths": dirs
    })
}

fn context(m: &Method) -> Value {
    let mut code = BTreeMap::new();
    let mut guards = vec![];
    let mut exits = vec![];
    let mut size = 0;
    for (i, s) in m.clean.lines().enumerate() {
        if matches!(s.trim(), "" | "{" | "}" | "};") {
            continue;
        }
        let row = m.first + i;
        let s = s.trim_end();
        size += s.chars().count() + 10;
        code.insert(row, s);
        if GUARD.is_match(s) {
            guards.push(row);
        }
        if EXIT.is_match(s) {
            exits.push(row);
        }
    }
    let mut notes = m
        .docs
        .iter()
        .chain(&m.comments)
        .cloned()
        .collect::<Vec<_>>();
    notes.sort_by_key(|x| x["line"].as_u64());
    notes.truncate(6);
    for note in &mut notes {
        let s = note["text"]
            .as_str()
            .unwrap()
            .chars()
            .take(400)
            .collect::<String>();
        size += s.chars().count();
        note["text"] = json!(s);
    }
    let omitted = (code.is_empty() || size > 3000).then_some("empty_or_over_budget");
    if omitted.is_some() {
        code.clear();
    }
    json!({"code":code,"guards":guards,"exits":exits,"notes":notes,"omitted":omitted})
}

struct Doc<'a> {
    file: &'a str,
    line: usize,
    text: String,
}

fn docs<'a>(repo: &Repo, index: &'a Inventory) -> Vec<Doc<'a>> {
    let mut out = vec![];
    for f in &index.files["md"] {
        let mut fenced = false;
        for (i, s) in repo.files[Path::new(f)].lines().enumerate() {
            let s = s.trim();
            if s.starts_with("```") || s.starts_with("~~~") {
                fenced = !fenced;
            } else if !fenced && !s.is_empty() {
                out.push(Doc {
                    file: f,
                    line: i + 1,
                    text: s.chars().take(550).collect(),
                });
            }
        }
    }
    out
}

fn suggest(
    rows: &mut [Value],
    methods: &[&Method],
    docs: &[Doc<'_>],
    tests: &[&Method],
    device: &str,
) -> Result<()> {
    if rows.is_empty() || docs.is_empty() && tests.is_empty() {
        return Ok(());
    }
    let queries = crate::embedding::encode(
        &methods.iter().map(|m| m.desc.clone()).collect::<Vec<_>>(),
        device,
    )?;
    for (role, pool) in [
        (
            "docs",
            docs.iter()
                .map(|d| rank::plain(&d.text))
                .collect::<Vec<_>>(),
        ),
        (
            "tests",
            tests.iter().map(|t| t.desc.clone()).collect::<Vec<_>>(),
        ),
    ] {
        if pool.is_empty() || rows.iter().all(|r| !r[role].as_array().unwrap().is_empty()) {
            continue;
        }
        let vectors = crate::embedding::encode(&pool, device)?;
        for (row, query) in rows.iter_mut().zip(&queries) {
            if !row[role].as_array().unwrap().is_empty() {
                continue;
            }
            let Some((i, score)) = vectors
                .iter()
                .enumerate()
                .map(|(i, v)| (i, rank::dot(query, v)))
                .max_by(|(i, a), (j, b)| a.total_cmp(b).then(j.cmp(i)))
            else {
                continue;
            };
            let (file, line) = if role == "docs" {
                (docs[i].file, docs[i].line)
            } else {
                (tests[i].file.as_str(), tests[i].line)
            };
            row["suggestions"][role] =
                json!({"file":file,"line":line,"cosine":(score*10000.).round_ties_even()/10000.});
        }
    }
    Ok(())
}

pub(super) fn build(
    repo: &Repo,
    index: &Inventory,
    request: &Value,
    device: &str,
) -> Result<Value> {
    let selected = request["symbols"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let names = count(index.code.iter().map(|m| m.name.as_str()));
    let literals = count(
        index
            .code
            .iter()
            .flat_map(|m| m.literals.keys().map(String::as_str)),
    );
    let mut owners = HashMap::new();
    for m in &index.code {
        *owners.entry((&m.owner, &m.name)).or_insert(0) += 1;
    }
    let docs = docs(repo, index);
    let mut mentions = HashMap::<_, Vec<_>>::new();
    let mut commands = HashMap::<_, Vec<_>>::new();
    for doc in &docs {
        for word in re!(r"[\w-]+")
            .find_iter(&doc.text)
            .map(|v| v.as_str())
            .collect::<BTreeSet<_>>()
        {
            if index.commands.iter().any(|(cmd, ..)| cmd == word) {
                commands
                    .entry(word)
                    .or_default()
                    .push(json!({"file":doc.file,"line":doc.line,"via":"console_script"}));
            }
        }
        for word in re!(r"[a-zA-Z_]\w*")
            .find_iter(&doc.text)
            .map(|v| v.as_str())
            .collect::<BTreeSet<_>>()
        {
            if names.contains_key(word)
                && (word.chars().count() >= 6 || doc.text.contains(&format!("`{word}`")))
            {
                mentions
                    .entry(word)
                    .or_default()
                    .push(json!({"file":doc.file,"line":doc.line,"via":"identifier"}));
            }
        }
    }
    let mut callers = HashMap::<_, Vec<_>>::new();
    let mut ignored = HashMap::<_, Vec<_>>::new();
    let mut typed = HashMap::<_, Vec<_>>::new();
    let mut asserted = HashMap::<_, Vec<_>>::new();
    for t in &index.tests {
        for (v, n) in &t.asserted {
            if literals.get(v.as_str()) == Some(&1) {
                let mut site = t.site();
                site["via"] = json!("asserted_literal");
                site["assertion_lines"] = json!([n]);
                asserted.entry(v).or_default().push(site);
            }
        }
        let mut checked = t.checks.clone();
        for o in &t.observations {
            let key = o["name"].as_str().unwrap();
            let lines = o["checks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["line"].as_u64().unwrap() as usize)
                .collect::<Vec<_>>();
            checked.entry(key.to_owned()).or_default().extend(&lines);
            let mut site = t.site();
            site["assertion_lines"] = json!(lines);
            typed
                .entry((o["owner"].as_str().unwrap(), key))
                .or_default()
                .push(site);
        }
        for key in t
            .syntax_calls
            .iter()
            .chain(checked.keys())
            .collect::<BTreeSet<_>>()
        {
            if let Some((&name, _)) = names.get_key_value(key.as_str()) {
                let mut site = t.site();
                site["assertion_lines"] = json!(checked.get(key).cloned().unwrap_or_default());
                (if t.ignored {
                    &mut ignored
                } else {
                    &mut callers
                })
                .entry(name)
                .or_default()
                .push(site);
            }
        }
    }
    let mut indirect = HashMap::<_, Vec<_>>::new();
    for m in &index.code {
        let Some(t) = callers
            .get(m.name.as_str())
            .and_then(|v| v.first())
            .filter(|_| names[m.name.as_str()] == 1)
        else {
            continue;
        };
        for call in &m.syntax_calls {
            if call != &m.name && names.get(call.as_str()) == Some(&1) {
                indirect.entry(call).or_default().push(json!({
                    "via": m.name,
                    "file": m.file,
                    "line": m.line,
                    "test": t["name"],
                    "test_file": t["file"],
                    "test_line": t["line"]
                }));
            }
        }
    }
    let mut entries = vec![];
    for m in &index.code {
        let name = m.name.as_str();
        if !selected.is_empty() && !selected.contains(name) {
            continue;
        }
        let ambiguous = names[name] > 1;
        let mut doc_refs = m
            .docs
            .iter()
            .map(|d| json!({"file":m.file,"line":d["line"],"via":"attached"}))
            .collect::<Vec<_>>();
        let mut published = vec![];
        let mut entry = false;
        for (cmd, p, func, _) in &index.commands {
            if p != Path::new(&m.file) {
                continue;
            }
            published.push(cmd.as_str());
            if func == name {
                entry = true;
                doc_refs.extend(commands.get(cmd.as_str()).into_iter().flatten().cloned());
            }
        }
        published.sort();
        let category = category(m, &published, entry);
        if !ambiguous {
            doc_refs.extend(mentions.get(name).into_iter().flatten().cloned());
        }
        doc_refs.truncate(3);
        let mut tests = if !ambiguous {
            callers.get(name)
        } else if !m.owner.is_empty() && owners[&(&m.owner, &m.name)] == 1 {
            typed.get(&(m.owner.as_str(), name))
        } else {
            None
        }
        .cloned()
        .unwrap_or_default();
        for (message, n) in &m.literals {
            for site in asserted.get(message).into_iter().flatten() {
                let mut site = site.clone();
                site["source_line"] = json!(n);
                tests.push(site);
            }
        }
        tests.sort_by_key(|t| t["assertion_lines"].as_array().unwrap().is_empty());
        tests.truncate(3);
        let state = match (!tests.is_empty(), !doc_refs.is_empty()) {
            (true, true) => "both",
            (true, false) => "test_only",
            (false, true) => "doc_only",
            _ if ambiguous => "unresolved_name",
            _ => "neither",
        };
        let evidence = context(m);
        let n = evidence["guards"].as_array().unwrap().len();
        let k = evidence["exits"].as_array().unwrap().len();
        let direct = ignored
            .get(name)
            .filter(|_| !ambiguous)
            .into_iter()
            .flatten()
            .take(3)
            .collect::<Vec<_>>();
        let via = indirect
            .get(&m.name)
            .into_iter()
            .flatten()
            .take(2)
            .collect::<Vec<_>>();
        let priority = (
            category["scope"] == "product_candidate",
            state == "neither" && via.is_empty(),
            !ambiguous,
            n > 0 && k > 0,
            evidence["omitted"].is_null(),
            n + k,
        );
        let row = json!({
            "file": m.file,
            "line": m.line,
            "name": name,
            "category": category,
            "links": state,
            "ambiguous_name": ambiguous,
            "docs": doc_refs,
            "tests": tests,
            "ignored_test_hints": direct,
            "indirect_test_hints": via,
            "suggestions": {},
            "context": evidence
        });
        entries.push((std::cmp::Reverse(priority), row, m));
    }
    entries.sort_by_key(|v| v.0);
    let active = index
        .tests
        .iter()
        .filter(|t| !t.ignored)
        .collect::<Vec<_>>();
    let product = entries
        .iter()
        .filter(|v| v.1["category"]["scope"] == "product_candidate")
        .map(|v| &v.1)
        .collect::<Vec<_>>();
    let missing = selected
        .into_iter()
        .filter(|s| !names.contains_key(*s))
        .collect::<Vec<_>>();
    let mut coverage = index.coverage();
    let empty = |v: &Value| v.as_array().unwrap().is_empty();
    let displayed = entries.len().min(limit(request));
    let published = product
        .iter()
        .filter(|r| !empty(&r["category"]["published_commands"]))
        .count();
    let without_hints = product
        .iter()
        .filter(|r| r["links"] == "neither" && empty(&r["indirect_test_hints"]))
        .count();
    let only_ignored = product
        .iter()
        .filter(|r| !empty(&r["ignored_test_hints"]) && empty(&r["tests"]))
        .count();
    let asserted = product
        .iter()
        .filter(|r| {
            r["tests"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| !empty(&t["assertion_lines"]))
        })
        .count();
    let extra = json!({
        "selected": entries.len(),
        "displayed": displayed,
        "deferred": entries.len() - displayed,
        "support": entries.len() - product.len(),
        "product_candidates": product.len(),
        "console_scripts": index.commands.len(),
        "published_module_functions": published,
        "neither_without_indirect_hint": without_hints,
        "components": count(product.iter().map(|r| r["category"]["component"].as_str().unwrap())),
        "roles": count(product.iter().map(|r| r["category"]["role"].as_str().unwrap())),
        "product_links": count(product.iter().map(|r| r["links"].as_str().unwrap())),
        "ignored_tests": index.tests.len() - active.len(),
        "only_ignored_direct_hints": only_ignored,
        "assertion_hints": asserted
    });
    coverage
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let mut rows = vec![];
    let mut methods = vec![];
    let complete = displayed == entries.len() && missing.is_empty() && index.skipped.is_empty();
    for (_, v, m) in entries.into_iter().take(displayed) {
        rows.push(v);
        methods.push(m);
    }
    suggest(&mut rows, &methods, &docs, &active, device)?;
    Ok(json!({
        "protocol": 1,
        "plugin": "behavior",
        "mode": "code_first",
        "functions": rows,
        "complete": complete,
        "skipped": index.skipped,
        "missing_symbols": missing,
        "claims": [],
        "review": [],
        "errors": [],
        "findings": [],
        "coverage": coverage
    }))
}

#[test]
fn partial_context_never_reaches_the_model() {
    let m = Method {
        clean: format!("if value {{\nreturn {};\n}}", "x".repeat(3000)),
        first: 47,
        ..Method::default()
    };
    let ctx = context(&m);
    assert_eq!(ctx["omitted"], "empty_or_over_budget");
    assert_eq!(ctx["code"], json!({}));
    assert_eq!(ctx["guards"], json!([47]));
    assert_eq!(ctx["exits"], json!([48]));
}
