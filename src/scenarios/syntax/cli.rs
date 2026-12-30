//! Check single-line literal shell invocations against a unique clap derive
//! parser. Dynamic declarations, ambiguous flattened types and foreign binaries
//! do not supply a closed set of options.
use super::*;
mod numeric;
use numeric::Numbers;

fn kebab(s: &str) -> String {
    let s = re!(r"([A-Z])([A-Z][a-z])").replace_all(s, "$1-$2");
    re!(r"([a-z0-9])([A-Z])")
        .replace_all(&s, "$1-$2")
        .replace('_', "-")
        .to_lowercase()
}
fn examples(src: &str, program: &str) -> Vec<(usize, Vec<String>)> {
    let mut fence = None;
    let mut excluded = 0;
    let mut skip = false;
    let mut shell = false;
    let mut out = vec![];
    let invalid = |s: &str| {
        historical(s)
            || re!(r"(?i)\b(invalid|incorrect|broken|fails?|errors?|avoid|anti-pattern)\b|do not")
                .is_match(s)
    };
    for (i, raw) in src.lines().map(str::trim).enumerate() {
        if raw.starts_with("```") || raw.starts_with("~~~") {
            if let Some(open) = fence {
                if raw == open {
                    fence = None;
                }
            } else {
                fence = Some(&raw[..3]);
                shell = matches!(
                    raw[3..].trim(),
                    "" | "sh" | "shell" | "bash" | "zsh" | "console"
                );
            }
            continue;
        }
        if fence.is_none() {
            if raw.starts_with('#') {
                let level = raw.len() - raw.trim_start_matches('#').len();
                if level <= excluded {
                    excluded = 0;
                }
                if excluded == 0 && invalid(raw) {
                    excluded = level;
                }
            }
            if !raw.is_empty() {
                skip = invalid(raw);
            }
            continue;
        }
        if raw.starts_with('#') {
            skip = invalid(raw);
            continue;
        }
        if !shell || skip || excluded != 0 || raw.chars().count() > 2048 {
            continue;
        }
        let raw = raw.strip_prefix("$ ").unwrap_or(raw).trim();
        let raw = raw
            .split_once(" #")
            .map_or(raw, |(line, _)| line.trim_end());
        if re!(r"[$`|;&<>*\\#]").is_match(raw) {
            continue;
        }
        let Some(mut words) = shlex::split(raw) else {
            continue;
        };
        if words.first().is_some_and(|s| s == "cargo")
            && words.get(1).is_some_and(|s| s == "run")
            && let Some(end) = words.iter().position(|s| s == "--")
        {
            if !words[2..end].iter().all(|s| {
                matches!(
                    s.as_str(),
                    "--release" | "--offline" | "--locked" | "--quiet" | "-q"
                )
            }) {
                continue;
            }
            words.splice(..=end, [program.to_string()]);
        }
        if words.is_empty()
            || !["", "./", "target/debug/", "target/release/"]
                .iter()
                .any(|s| words[0].strip_prefix(s) == Some(program))
        {
            continue;
        }
        words.remove(0);
        if words.iter().any(|s| {
            matches!(s.as_str(), "--" | "--help" | "--version" | "...")
                || s.starts_with('-') && !s.starts_with("--")
        }) {
            continue;
        }
        out.push((i + 1, words));
    }
    out
}
fn declaration_row(n: N) -> usize {
    if matches!(n.kind(), "struct_item" | "enum_item") {
        n.attrs()
            .iter()
            .find(|a| a.kind() == "attribute_item" || a.s().starts_with("///"))
            .map_or(n.row(), |a| a.row())
    } else {
        n.row()
    }
}
fn options(field: N) -> Vec<(String, usize)> {
    let mut out = vec![];
    for attr in field
        .attrs()
        .into_iter()
        .filter(|n| n.kind() == "attribute_item")
    {
        let Some(tree) = attr
            .code()
            .next()
            .filter(|a| a.code().next().is_some_and(|n| n.s() == "arg"))
            .and_then(|n| n.f("arguments"))
        else {
            out.push((String::new(), attr.row()));
            continue;
        };
        let mut opt = String::new();
        let mut row = 0;
        for token in tree.all().into_iter().skip(1) {
            if matches!(token.kind(), "," | ")") {
                if !opt.is_empty() {
                    out.push((std::mem::take(&mut opt), row));
                }
            } else {
                if opt.is_empty() {
                    row = token.row();
                }
                opt.push_str(token.s());
            }
        }
    }
    out
}
fn long_names(options: &[(String, usize)], ident: &str) -> Vec<String> {
    options
        .iter()
        .filter_map(|(s, _)| {
            if s == "long" {
                Some(format!("--{ident}"))
            } else {
                re!(r#"^long="([\w-]+)"$"#)
                    .captures(s)
                    .map(|m| format!("--{}", &m[1]))
            }
        })
        .collect()
}
type Owners<'a> = BTreeMap<&'a str, Vec<(&'a Path, N<'a>)>>;
#[derive(Clone)]
struct OptionSpec<'a> {
    name: String,
    ident: &'a str,
    location: Value,
    constraints: Vec<(bool, String, Value)>,
    numbers: Numbers,
    alternatives: Vec<Vec<String>>,
    enum_ref: Option<Value>,
    from_env: bool,
    global: bool,
    hidden: bool,
}
fn choices(owners: &Owners, key: &str) -> Option<(Value, Vec<Vec<String>>)> {
    let [(path, n)] = owners.get(key)?.as_slice() else {
        return None;
    };
    if !n.annotations().contains("ValueEnum") {
        return None;
    }
    let mut out = vec![];
    for v in n.f("body")?.code().filter(|v| v.kind() == "enum_variant") {
        let attrs = v.annotations();
        if !attrs.is_empty()
            && !re!(r#"^(?:#\[value\(\s*alias\s*=\s*"[\w-]+"\s*\)\])+$"#).is_match(&attrs)
        {
            return None;
        }
        let mut group = vec![kebab(v.field("name"))];
        group.extend(
            re!(r#""([\w-]+)""#)
                .captures_iter(&attrs)
                .map(|m| m[1].to_owned()),
        );
        out.push(group);
    }
    (!out.is_empty()).then(|| (site(path, declaration_row(*n), "clap choices"), out))
}
fn unique(flags: &[OptionSpec]) -> bool {
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    flags
        .iter()
        .all(|f| names.insert(&f.name) && ids.insert(f.ident))
}
// An environment fallback changes the effective value, not the option
// spelling. Numbers::parse still abstains on environment-dependent defaults.
fn changes_option_names(attrs: &str) -> bool {
    re!(r"\b(cfg|cfg_attr|rename_all|flatten_help|external_subcommand|overrides_with\w*|trailing_var_arg|last|alias\w*|visible_alias\w*|id|from_global|raw)\b").is_match(attrs)
}

fn declarations<'a>(
    owners: &Owners<'a>,
    path: &'a Path,
    n: N<'a>,
    parent: bool,
    depth: usize,
    seen: &mut HashSet<usize>,
) -> Option<Vec<OptionSpec<'a>>> {
    let body = n.f("body")?;
    if depth > 5 || !seen.insert(body.0.id()) {
        return None;
    }
    let mut nested = |kind: &str| {
        let [(path, node)] = owners.get(kind.rsplit("::").next()?)?.as_slice() else {
            return None;
        };
        declarations(owners, path, *node, false, depth + 1, seen)
    };
    if body.kind() == "ordered_field_declaration_list" {
        let [ty] = body.children()[..] else {
            return None;
        };
        return nested(ty.s());
    }
    let mut out = vec![];
    for arg in body.code().filter(|c| c.kind() == "field_declaration") {
        let attrs = arg.annotations();
        if changes_option_names(&attrs) {
            return None;
        }
        let ty = arg.field("type");
        if re!(r"#\[command\(\s*flatten\s*\)\]").is_match(&attrs) {
            out.extend(nested(ty)?);
            continue;
        }
        if attrs.contains("subcommand") {
            if parent {
                continue;
            }
            return None;
        }
        if attrs.is_empty() {
            continue;
        }
        let opts = options(arg);
        let ident = arg.field("name");
        let Some(name) = long_names(&opts, &kebab(ident)).into_iter().next() else {
            if attrs.contains("long") {
                return None;
            }
            continue;
        };
        let mut constraints = vec![];
        for (opt, row) in &opts {
            if let Some(m) = re!(r#"^(requires|conflicts_with)="(\w+)"$"#).captures(opt) {
                constraints.push((
                    &m[1] == "conflicts_with",
                    m[2].into(),
                    site(path, *row, "clap constraint"),
                ));
            }
            if re!(r#"^conflicts_with_all=\[\s*"\w+"(?:\s*,\s*"\w+")*\s*,?\s*\]$"#).is_match(opt) {
                for m in re!(r#""(\w+)""#).captures_iter(opt) {
                    constraints.push((true, m[1].to_string(), site(path, *row, "clap constraint")));
                }
            }
        }
        let mut alternatives = vec![];
        let mut enum_ref = None;
        if opts.iter().any(|(s, _)| s == "value_enum")
            && !attrs.contains("ignore_case")
            && !attrs.contains("value_parser")
            && let Some((location, values)) = choices(
                owners,
                ty.trim_start_matches("Option<")
                    .trim_end_matches('>')
                    .rsplit("::")
                    .next()?,
            )
        {
            alternatives = values;
            enum_ref = Some(location);
        }
        out.push(OptionSpec {
            name,
            ident,
            location: site(path, arg.row(), "clap option"),
            constraints,
            numbers: Numbers::parse(&opts, ty),
            alternatives,
            enum_ref,
            from_env: opts
                .iter()
                .any(|(key, _)| key == "env" || key.starts_with("env=")),
            global: opts
                .iter()
                .any(|(s, _)| matches!(s.as_str(), "global" | "global=true")),
            hidden: re!(r"\b(?:hide|skip)\b").is_match(&attrs),
        });
    }
    unique(&out).then_some(out)
}

fn invocation(
    a: &mut Audit,
    words: &[String],
    flags: &[OptionSpec],
    command: &str,
    refs: Vec<Value>,
) {
    let mut supplied = vec![];
    let mut keys = HashSet::new();
    for (i, word) in words
        .iter()
        .enumerate()
        .filter(|(_, s)| s.starts_with("--"))
    {
        let (key, value) = word.split_once('=').unwrap_or_else(|| {
            (
                word.as_str(),
                words
                    .get(i + 1)
                    .filter(|s| !s.starts_with("--"))
                    .map_or("", String::as_str),
            )
        });
        if !re!(r"^--[a-zA-Z][\w-]*$").is_match(key) || !keys.insert(key) {
            return;
        }
        supplied.push((key, value));
    }
    let mut emit =
        |rule: &str, subject: &str, problem: bool, message: String, extra: Vec<Value>| {
            let mut evidence = refs.clone();
            evidence.extend(extra);
            compare(
                a,
                rule,
                &format!("{command} {subject}"),
                evidence,
                problem.then(|| format!("{command} {message}")),
            );
        };
    for (key, value) in supplied {
        let Some(flag) = flags.iter().find(|f| f.name == key) else {
            emit(
                "rust-command-flag",
                key,
                true,
                format!(
                    "uses {key} outside its recognized clap options. Check the command scope, aliases and dynamic registration."
                ),
                vec![],
            );
            continue;
        };
        for (conflict, ident, location) in &flag.constraints {
            let Some(other) = flags.iter().find(|o| o.ident == ident) else {
                continue;
            };
            let name = &other.name;
            if other.from_env && !keys.contains(name.as_str()) {
                // An omitted companion may be supplied by the user's environment.
                continue;
            }
            let (rule, message) = if *conflict {
                (
                    "rust-command-conflict",
                    format!("combines {key} and {name}, which clap declares mutually exclusive."),
                )
            } else {
                (
                    "rust-command-requires",
                    format!("uses {key} without {name}, which clap requires."),
                )
            };
            emit(
                rule,
                &format!("{key} {name}"),
                keys.contains(name.as_str()) == *conflict,
                message,
                vec![location.clone(), other.location.clone()],
            );
        }
        if !re!(r"^[\w-]+$").is_match(value) {
            continue;
        }
        let subject = format!("{key} {value}");
        if let Some(location) = &flag.enum_ref {
            emit(
                "rust-command-choice",
                &subject,
                !flag.alternatives.iter().flatten().any(|s| s == value),
                format!("passes {value} to {key}, outside the declared clap choices."),
                vec![flag.location.clone(), location.clone()],
            );
        }
        if let Some((low, high, row)) = flag.numbers.range
            && re!(r"^[0-9]{1,18}$").is_match(value)
        {
            emit(
                "rust-command-range",
                &subject,
                !(low..=high).contains(&value.parse::<i64>().unwrap()),
                format!("passes {value} to {key}, outside the declared range {low} to {high}."),
                vec![site(
                    flag.location["path"].as_str().unwrap(),
                    row,
                    "clap range",
                )],
            );
        }
    }
}

/// A second target must be explicitly distinct from the package's implicit main.
fn uses_implicit_main(cargo: &toml::Value, pkg: &toml::Value, program: &str) -> bool {
    let Some(bins) = cargo.get("bin") else {
        return true;
    };
    let Some(entries) = bins.as_array() else {
        return false;
    };
    pkg.get("default-run").and_then(toml::Value::as_str) == Some(program)
        && entries.iter().all(|bin| {
            let Some(name) = bin.get("name").and_then(toml::Value::as_str) else {
                return false;
            };
            let Some(path) = bin.get("path").and_then(toml::Value::as_str) else {
                return false;
            };
            name != program
                && !path.is_empty()
                && Path::new(path) != Path::new("src/main.rs")
                && Path::new(path)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
        })
}

fn package(repo: &Repo, a: &mut Audit, root: &Path, owners: Owners) {
    let Ok(cargo) = toml::from_str::<toml::Value>(&repo.auxiliary[&root.join("Cargo.toml")]) else {
        return;
    };
    let Some(pkg) = cargo.get("package") else {
        return;
    };
    let Some(program) = pkg.get("name").and_then(toml::Value::as_str) else {
        return;
    };
    if !uses_implicit_main(&cargo, pkg, program) {
        return;
    }
    if pkg.get("autobins").and_then(toml::Value::as_bool) == Some(false)
        || !repo.files.contains_key(&root.join("src/main.rs"))
        || !owners
            .values()
            .flatten()
            .any(|(_, n)| n.1.contains("clap::"))
    {
        return;
    }
    let flattened = owners
        .values()
        .flatten()
        .flat_map(|(_, n)| {
            re!(r"#\[command\(\s*flatten\s*\)\]\s*(?:pub\s+)?\w+\s*:\s*(?:\w+::)*(\w+)")
                .captures_iter(n.s())
                .map(|m| m[1].to_string())
        })
        .collect::<HashSet<_>>();
    let candidates = owners
        .values()
        .flatten()
        .filter(|(_, n)| {
            n.kind() == "struct_item"
                && !flattened.contains(n.field("name"))
                && n.annotations().contains("Parser")
        })
        .copied()
        .collect::<Vec<_>>();
    let [(path, parser)] = candidates[..] else {
        return;
    };
    let fields = parser
        .f("body")
        .into_iter()
        .flat_map(N::code)
        .filter(|n| n.kind() == "field_declaration")
        .collect::<Vec<_>>();
    let subs = fields
        .iter()
        .copied()
        .filter(|n| n.annotations().contains("subcommand"))
        .collect::<Vec<_>>();
    let mut commands = BTreeMap::new();
    let mut parent = vec![];
    let mut enum_ref = None;
    if subs.is_empty() {
        commands.insert(String::new(), (path, parser));
    } else if let [sub] = subs[..] {
        let Some(options) = declarations(&owners, path, parser, true, 0, &mut HashSet::new())
        else {
            return;
        };
        parent = options;
        let name = sub.field("type").rsplit("::").next().unwrap();
        let Some([(module, n)]) = owners.get(name).map(Vec::as_slice) else {
            return;
        };
        if !n.annotations().contains("Subcommand") {
            return;
        }
        let mut closed = fields
            .iter()
            .all(|f| f.0 == sub.0 || f.annotations().contains("long"));
        for variant in n
            .f("body")
            .into_iter()
            .flat_map(N::code)
            .filter(|v| v.kind() == "enum_variant")
        {
            if variant.annotations().is_empty() {
                commands.insert(kebab(variant.field("name")), (*module, variant));
            } else {
                closed = false;
            }
        }
        if closed && !commands.is_empty() {
            enum_ref = Some(site(module, declaration_row(*n), "clap subcommands"));
        }
    } else {
        return;
    }
    let mut resolved = BTreeMap::new();
    let mut public = BTreeMap::new();
    let mut exposed = vec![];
    let expose = |name: &str, f: &OptionSpec| coverage::Flag {
        owner: name.into(),
        name: f.name.clone(),
        location: f.location.clone(),
        values: f.alternatives.clone(),
    };
    for (name, (path, owner)) in &commands {
        if !name.is_empty() {
            public.insert(
                name.clone(),
                site(path, declaration_row(*owner), "clap subcommand"),
            );
        }
        let Some(mut flags) = declarations(&owners, path, *owner, false, 0, &mut HashSet::new())
        else {
            continue;
        };
        flags.extend(parent.iter().filter(|f| f.global).cloned());
        if !unique(&flags) {
            continue;
        }
        exposed.extend(
            flags
                .iter()
                .filter(|f| {
                    !(f.hidden
                        || !name.is_empty()
                            && f.global
                            && parent.iter().any(|p| p.ident == f.ident))
                })
                .map(|f| expose(name, f)),
        );
        resolved.insert(name, flags);
    }
    exposed.extend(parent.iter().filter(|f| !f.hidden).map(|f| expose("", f)));
    coverage::check(repo, a, root, program, &public, &exposed);
    for (doc, s) in repo
        .files
        .iter()
        .filter(|(p, _)| ext(p) == "md" && (folder(p) == root || folder(p) == root.join("docs")))
    {
        for (line, raw) in prose(s) {
            if let Some(m) = re!(r"^(?:[-*] )?`([\w.-]+) ([\w-]+) (--[\w-]+)` (.{1,400}?)(?:\. |$)")
                .captures(raw)
                && &m[1] == program
                && let Some(flags) = resolved.get(&m[2].to_string())
            {
                for f in flags.iter().filter(|f| f.name == m[3]) {
                    f.numbers.compare(
                        a,
                        Path::new(f.location["path"].as_str().unwrap()),
                        &format!("{program} {} {}", &m[2], &m[3]),
                        &m[4],
                        site(doc, line, "documentation"),
                    );
                }
            }
        }
        for (row, words) in examples(s, program) {
            let name = if subs.is_empty() {
                ""
            } else {
                words.first().map_or("", String::as_str)
            };
            let Some((path, owner)) = commands.get(name) else {
                if let Some(location) = &enum_ref
                    && name != "help"
                    && re!(r"^[a-z][a-z0-9-]*$").is_match(name)
                {
                    compare(
                        a,
                        "rust-command-subcommand",
                        &format!("{program} {name}"),
                        vec![site(doc, row, "example"), location.clone()],
                        Some(format!(
                            "{program} has no recognized clap subcommand named {name}. Check the example against the intended version and any extensions."
                        )),
                    );
                }
                continue;
            };
            if let Some(flags) = resolved.get(&name.to_string()).filter(|f| !f.is_empty()) {
                let args = if subs.is_empty() {
                    &words[..]
                } else {
                    &words[1..]
                };
                invocation(
                    a,
                    args,
                    flags,
                    format!("{program} {name}").trim(),
                    vec![
                        site(doc, row, "example"),
                        site(path, declaration_row(*owner), "clap command"),
                    ],
                );
            }
        }
    }
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let mut packages = BTreeMap::<_, Owners>::new();
    for (path, tree) in
        roots(repo).filter(|(p, n)| ext(p) == "rs" && !n.0.has_error() && n.1.contains("#[derive"))
    {
        let Some(root) = path
            .ancestors()
            .skip(1)
            .find(|p| repo.auxiliary.contains_key(&p.join("Cargo.toml")))
        else {
            continue;
        };
        if !path.starts_with(root.join("src")) || path.starts_with(root.join("src/bin")) {
            continue;
        }
        for n in tree
            .walk()
            .filter(|n| matches!(n.kind(), "struct_item" | "enum_item" | "trait_item"))
        {
            let attrs = n.annotations();
            if re!(r"#\[derive\([^)]*\b(Parser|Args|Subcommand|ValueEnum)\b").is_match(&attrs)
                && !re!(r"\b(cfg|cfg_attr|rename_all|infer_long_args|external_subcommand)\b")
                    .is_match(&attrs)
            {
                packages
                    .entry(root)
                    .or_default()
                    .entry(n.field("name"))
                    .or_default()
                    .push((path, n));
            }
        }
    }
    for (root, owners) in packages {
        package(repo, a, root, owners);
    }
    numeric::options(repo, a);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_only() {
        assert_eq!(
            examples(
                "```sh\ncargo run --offline -- scan --full\ntool --flag $VALUE\ntool --full | cat\n```",
                "tool"
            ),
            vec![(2, vec!["scan".to_string(), "--full".into()])]
        );
        assert_eq!(kebab("HTTPServer"), "http-server");
    }
}
