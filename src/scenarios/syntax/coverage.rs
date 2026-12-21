//! Compare public options and subcommands with explicit reference lists.
//! Ignore partial lists and ambiguous ownership, and count aliases as coverage.
use super::*;
pub(super) struct Flag {
    pub owner: String,
    pub name: String,
    pub location: Value,
    pub values: Vec<Vec<String>>,
}
pub(super) fn check(
    repo: &Repo,
    a: &mut Audit,
    root: &Path,
    program: &str,
    commands: &BTreeMap<String, Value>,
    flags: &[Flag],
) {
    if flags.is_empty() && commands.is_empty() {
        return;
    }
    let mut owners = HashMap::<_, HashSet<_>>::new();
    for flag in flags {
        owners.entry(&flag.name).or_default().insert(&flag.owner);
    }
    let title = re!(
        r"(?i)^(?:(?:CLI |Command[ -]line |Global )?(?:options|flags)(?: reference)?|(?:CLI )?(?:commands|subcommands)(?: reference)?|CLI reference|Command[ -]line reference)$"
    );
    let partial = re!(
        r"(?i)\b(?:some|selected|partial|common|examples?|etc|including|among others)\b|…|\.\.\."
    );
    let long = re!(r"--[A-Za-z][\w-]*");
    for doc in ["README.md", "CLI.md", "docs/cli.md", "docs/CLI.md"].map(|s| root.join(s)) {
        let Some(data) = repo.files.get(&doc) else {
            continue;
        };
        let rows = reference_section(data, title);
        if rows.iter().any(|(_, s)| {
            !long.is_match(s) && partial.is_match(s)
                || re!(r"^\s*(?:[-*] )?`[\w.-]+ (?:[\w-]+ )?--").is_match(s)
                    && !s.contains(&format!("`{program} "))
        }) {
            continue;
        }
        let mut names = HashSet::new();
        let mut listed = HashMap::<_, Vec<_>>::new();
        let mut commands_row = None;
        let mut flags_row = None;
        for (line, raw) in rows {
            for m in long.find_iter(raw) {
                if raw[..m.start()].ends_with(|c: char| c == '-' || c == '_' || c.is_alphanumeric())
                    || !owners.keys().any(|key| key.as_str() == m.as_str())
                {
                    continue;
                }
                listed.entry(m.as_str()).or_default().push((line, raw));
                flags_row.get_or_insert(line);
            }
            if let Some(m) = re!(r"^[\s#|*+`-]*(?:\d+[.)]\s+)?(.+)$").captures(raw) {
                let body = m.get(1).unwrap().as_str();
                let word = body
                    .strip_prefix(&format!("{program} "))
                    .unwrap_or(body)
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches(['`', '*', '|', ':']);
                if commands.contains_key(word) {
                    names.insert(word);
                    commands_row.get_or_insert(line);
                }
            }
        }
        let missing =
            |a: &mut Audit, rule: &str, key: &str, location: &Value, row, detail: &str| {
                let scope = format!("(PosixPath('{}'), '{key}')", doc.display());
                a.finding(
                    rule,
                    key,
                    format!(
                        "{key} {detail} in {}. Check the intended public interface.",
                        doc.display()
                    ),
                    vec![location.clone(), site(&doc, row, "CLI reference")],
                    "review",
                    Some(Path::new(&scope)),
                    None,
                );
            };
        if let Some(row) = commands_row {
            for (name, location) in commands {
                a.count("cli-undocumented-subcommand");
                if !names.contains(name.as_str()) {
                    missing(
                        a,
                        "cli-undocumented-subcommand",
                        &format!("{program} {name}"),
                        location,
                        row,
                        "is absent from the command list",
                    );
                }
            }
        }
        let Some(row) = flags_row else { continue };
        for f in flags {
            if owners[&f.name].len() > 1 || !f.owner.is_empty() && !names.contains(f.owner.as_str())
            {
                continue;
            }
            let label = [program, &f.owner, &f.name]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            a.count("cli-undocumented-flag");
            let Some(rows) = listed.get(f.name.as_str()) else {
                missing(
                    a,
                    "cli-undocumented-flag",
                    &label,
                    &f.location,
                    row,
                    "is absent from the option list",
                );
                continue;
            };
            if rows.len() != 1 || f.values.is_empty() {
                continue;
            }
            let (line, raw) = rows[0];
            let tail = raw.split_once(&f.name).unwrap().1;
            if partial.is_match(tail) || long.is_match(tail) {
                continue;
            }
            let Some(m) = re!(
                r"(?i)\b(?:(?:allowed|accepted|possible|valid) )?(?:values|choices)\s*[:=]\s*(.+)"
            )
            .captures(tail) else {
                continue;
            };
            let tokens = m[1]
                .trim()
                .trim_end_matches(['.', '|', ' '])
                .replace('`', "");
            let tokens = tokens.trim();
            if !re!(r"^[\w.-]+(?:(?:\s*[,|/]\s*|\s+or\s+)[\w.-]+)*$").is_match(tokens) {
                continue;
            }
            let values = re!(r"\s*[,|/]\s*|\s+or\s+")
                .split(tokens)
                .collect::<HashSet<_>>();
            if !values
                .iter()
                .all(|v| f.values.iter().flatten().any(|s| s == v))
            {
                continue;
            }
            for group in &f.values {
                a.count("cli-undocumented-value");
                if !group.iter().any(|s| values.contains(s.as_str())) {
                    missing(
                        a,
                        "cli-undocumented-value",
                        &format!("{label} {}", group[0]),
                        &f.location,
                        line,
                        "is absent from the listed choices",
                    );
                }
            }
        }
    }
}

pub fn entries(repo: &Repo) -> Vec<(String, PathBuf, String, usize)> {
    let mut out = vec![];
    let Some(src) = repo.auxiliary.get(Path::new("pyproject.toml")) else {
        return out;
    };
    let Ok(toml) = toml::from_str::<toml::Value>(src) else {
        return out;
    };
    let Some(scripts) = toml
        .get("project")
        .and_then(|v| v.get("scripts"))
        .and_then(toml::Value::as_table)
    else {
        return out;
    };
    for (command, target) in scripts {
        let Some(target) = target.as_str() else {
            continue;
        };
        let Some(m) = re!(r"^(\w+(?:\.\w+)*):(\w+)$").captures(target.trim()) else {
            continue;
        };
        let module = m[1].replace('.', "/");
        let choices = ["", "src/"]
            .into_iter()
            .flat_map(|base| {
                [
                    format!("{base}{module}.py"),
                    format!("{base}{module}/__init__.py"),
                ]
            })
            .map(PathBuf::from)
            .filter(|p| repo.files.contains_key(p))
            .collect::<Vec<_>>();
        let [path] = choices.as_slice() else { continue };
        let row = src
            .lines()
            .position(|s| {
                s.split_once('=').is_some_and(|(k, v)| {
                    k.trim().trim_matches(['\'', '"']) == command
                        && v.trim()
                            .strip_prefix(['\'', '"'])
                            .and_then(|s| s.strip_prefix(target))
                            .is_some_and(|s| s.starts_with(['\'', '"']))
                })
            })
            .map_or(1, |i| i + 1);
        out.push((command.clone(), path.clone(), m[2].to_string(), row));
    }
    out
}
fn string(n: N<'_>) -> Option<&str> {
    (n.kind() == "string" && !n.s().contains('\\') && n.s().starts_with(['\'', '"']))
        .then(|| n.s().trim_matches(['\'', '"']))
}
pub(super) fn python(repo: &Repo, a: &mut Audit) {
    let entries = entries(repo);
    let [(program, path, function, _)] = entries.as_slice() else {
        return;
    };
    let Some(tree) = repo.tree(path).filter(|n| !n.has_error()) else {
        return;
    };
    let mut fns = N(tree, &repo.files[path])
        .code()
        .map(|n| n.f("definition").unwrap_or(n))
        .filter(|n| {
            n.kind() == "function_definition"
                && n.field("name") == function
                && !n.s().starts_with("async ")
        });
    let Some(f) = fns.next().filter(|_| fns.next().is_none()) else {
        return;
    };
    let mut commands = BTreeMap::new();
    let mut groups = HashSet::new();
    let mut parsers = HashMap::new();
    let mut flags = vec![];
    for stmt in f
        .f("body")
        .into_iter()
        .flat_map(N::code)
        .filter(|n| n.kind() == "expression_statement")
        .filter_map(|n| n.code().next())
    {
        let (dest, call) = if stmt.kind() == "assignment" && stmt.f("type").is_none() {
            (
                stmt.f("left")
                    .filter(|n| n.kind() == "identifier")
                    .map(N::s),
                stmt.f("right"),
            )
        } else {
            (None, Some(stmt))
        };
        let Some(call) = call.filter(|c| c.kind() == "call") else {
            continue;
        };
        let Some(func) = call.f("function").filter(|n| {
            n.kind() == "attribute" && n.f("object").is_some_and(|n| n.kind() == "identifier")
        }) else {
            continue;
        };
        let receiver = func.field("object");
        let method = func.field("attribute");
        let mut args = vec![];
        let mut kw = HashMap::new();
        for arg in call.f("arguments").into_iter().flat_map(N::code) {
            match arg.kind() {
                "keyword_argument" | "dictionary_splat" => {
                    kw.insert(arg.field("name"), arg.f("value").unwrap_or(arg));
                }
                _ => args.push(arg),
            }
        }
        if receiver == "argparse"
            && method == "ArgumentParser"
            && let Some(dest) = dest
        {
            if !parsers.is_empty()
                || !args.is_empty()
                || ["", "parents", "prefix_chars"]
                    .iter()
                    .any(|k| kw.contains_key(*k))
            {
                return;
            }
            parsers.insert(dest, "");
            continue;
        }
        if kw.contains_key("") || kw.get("help").is_some_and(|v| string(*v).is_none()) {
            continue;
        }
        let location = site(path, call.row(), "CLI declaration");
        match method {
            "add_subparsers" if parsers.get(receiver) == Some(&"") => {
                groups.extend(dest);
            }
            "add_parser"
                if groups.contains(receiver) && args.len() == 1 && !kw.contains_key("aliases") =>
            {
                let Some(name) = string(args[0]).filter(|s| re!(r"^[a-z][\w-]*$").is_match(s))
                else {
                    continue;
                };
                if commands.insert(name.to_string(), location).is_some() {
                    return;
                }
                if let Some(key) = dest {
                    parsers.insert(key, name);
                }
            }
            "add_argument" if parsers.contains_key(receiver) => {
                let Some(args) = args.into_iter().map(string).collect::<Option<Vec<_>>>() else {
                    continue;
                };
                let long = args
                    .into_iter()
                    .filter(|s| re!(r"^--[A-Za-z][\w-]*$").is_match(s))
                    .collect::<Vec<_>>();
                let [name] = long.as_slice() else { continue };
                let values = kw
                    .get("choices")
                    .filter(|v| {
                        matches!(v.kind(), "tuple" | "list") && v.0.named_child_count() <= 100
                    })
                    .and_then(|v| {
                        v.code()
                            .map(|n| {
                                string(n)
                                    .filter(|s| re!(r"^[\w.-]+$").is_match(s))
                                    .map(|s| vec![s.to_string()])
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .unwrap_or_default();
                flags.push(Flag {
                    owner: parsers[receiver].into(),
                    name: (*name).into(),
                    location,
                    values,
                });
            }
            _ => {}
        }
    }
    check(repo, a, Path::new(""), program, &commands, &flags);
}

#[test]
fn explicit_option_inventory_needs_one_known_flag() {
    let guide = "# CLI reference\n- `--mode` choices: slow, fast\n";
    let files = [
        ("pyproject.toml", "[project.scripts]\napp='tool:main'"),
        (
            "tool.py",
            "import argparse\ndef main():\n    p=argparse.ArgumentParser()\n    p.add_argument('--mode',choices=['slow','fast','auto'])\n    p.add_argument('--size')",
        ),
        ("README.md", guide),
    ];
    let audit = fixture(&files);
    assert_eq!(audit.checks["cli-undocumented-value"], 3);
    assert_eq!(audit.items.len(), 2);
    let mut partial = files;
    partial[2].1 = "# Examples\n- `--mode` choices: slow, fast";
    assert!(fixture(&partial).items.is_empty());
}
