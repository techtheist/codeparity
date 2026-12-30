//! Follow explicit Python CLI registrations to argparse help, examples,
//! literal choice lists and opt-in server branches. Never invoke the CLI.
use super::super::syntax::entries;
use super::*;
#[derive(Clone)]
pub(super) enum Literal {
    Text(String),
    Items(Vec<String>),
}
type Constants<'a> = Map<&'a str, (usize, Literal)>;
fn literal(mut n: N, constants: &Constants) -> Option<Literal> {
    if n.is("identifier") {
        return constants.get(n.id()).map(|(_, value)| value.clone());
    }
    if matches!(n.func().id(), "set" | "frozenset") && n.args().len() == 1 {
        n = n.args()[0];
    }
    if let Some(s) = n.string() {
        return Some(Literal::Text(s));
    }
    if !matches!(n.kind(), "set" | "list" | "tuple") {
        return None;
    }
    let mut items = n.children().map(N::string).collect::<Option<Vec<_>>>()?;
    items.sort();
    Some(Literal::Items(items))
}
pub(super) fn constants<'a>(m: &Module<'a>) -> Constants<'a> {
    let mut constants = Map::new();
    for n in m.tree.children().filter(|n| {
        n.is("assignment") && !n.field("type").some() && !n.field("left").id().is_empty()
    }) {
        let key = n.field("left").id();
        if let Some(value) = literal(n.field("right"), &constants) {
            constants.insert(key, (n.line(), value));
        } else {
            constants.remove(key);
        }
    }
    constants
}
/// Check the first positional argument only when a registered program and parser agree.
fn choices(repo: &Repo, m: &Module, programs: &Set<&str>, a: &mut Audit) {
    let constants = constants(m);
    for f in m.functions() {
        let mut parsers = Map::new();
        for stmt in f.body().children() {
            let call = if stmt.is("assignment") {
                stmt.field("right")
            } else {
                stmt
            };
            if call.method() == "add_parser"
                && stmt.is("assignment")
                && let Some(Literal::Text(cmd)) = literal(call.arguments().at(0), &constants)
            {
                parsers.insert(stmt.field("left").id(), cmd);
            }
            if call.method() != "add_argument" {
                continue;
            }
            let value = literal(call.arguments().at(0), &constants);
            if matches!(value,Some(Literal::Text(ref s)) if s.starts_with('-')) {
                continue;
            }
            let (Some(cmd), Some(Literal::Text(arg))) =
                (parsers.remove(call.receiver().id()), value)
            else {
                continue;
            };
            let options = call.kw("choices");
            let Some(Literal::Items(allowed)) = literal(options, &constants) else {
                continue;
            };
            if call
                .keywords()
                .any(|k| matches!(k.name(), "" | "type" | "action"))
            {
                continue;
            }
            let origin = constants
                .get(options.id())
                .map_or(options.line(), |(line, _)| *line);
            for (doc, source) in repo
                .files
                .iter()
                .filter(|(p, _)| p.extension().is_some_and(|e| e == "md"))
            {
                for (i, line) in source.lines().enumerate() {
                    let Some(c) =
                        re!(r"^\s*(?:\$ )?([\w.-]+) +([^ ]+) +([\w.]+)(?:\s+.*)?$").captures(line)
                    else {
                        continue;
                    };
                    if !programs.contains(&c[1]) || c[2] != cmd {
                        continue;
                    }
                    a.count("cli-choice");
                    if allowed.iter().any(|s| *s == c[3]) {
                        continue;
                    }
                    let subject = format!("{} {cmd} {}", &c[1], &c[3]);
                    a.finding(
                        "cli-choice",
                        &subject,
                        format!("Documented command {subject} passes a value outside {arg} choices ({}).", allowed.join(", ")),
                        vec![site(doc, i + 1, "example"), site(m.path, call.line(), "argument"), site(m.path, origin, "choices")],
                        "disagreement",
                        Some(m.path),
                        None,
                    );
                }
            }
        }
    }
}
/// Compare unconditional defaults and choices in help with the same argparse declaration.
fn help(m: &Module, call: N, a: &mut Audit) {
    let help = call.kw("help");
    if help.line() != help.end() {
        return;
    }
    let Some(s) = help.string() else { return };
    if re!(r"(?i)\b(?:previously|formerly|deprecated|legacy|until|on windows|on linux|unless|if|when|except)\b").is_match(&s) {
        return;
    }
    let flags = call
        .args()
        .into_iter()
        .filter_map(N::string)
        .filter(|s| re!(r"^--?[\w-]+$").is_match(s))
        .collect::<Vec<_>>();
    let Some(flag) = flags
        .iter()
        .find(|s| s.starts_with("--"))
        .or_else(|| flags.first())
    else {
        return;
    };
    let mut owners = vec![];
    let mut parent = call.parent();
    while parent.some() {
        if matches!(parent.kind(), "class_definition" | "function_definition") {
            owners.push(parent.name());
        }
        parent = parent.parent();
    }
    owners.reverse();
    let owner = if owners.is_empty() {
        "<module>".to_string()
    } else {
        owners.join(".")
    };
    let subject = format!("{owner}/{flag}");
    let doc = site(m.path, help.line(), "help text");
    let defaults = re!(r#"(?i)[(\[](?:default(?: value)?|fallback)(?:\s*[:=]\s*|\s+(?:is |of |to )?)(['"]?)([\w.-]{1,60})(['"]?)[)\]]"#).captures_iter(&s).filter(|c| c[1] == c[3]).collect::<Vec<_>>();
    if let [c] = defaults.as_slice() {
        let claim = &c[2];
        let n = call.kw("default");
        let result = match Scalar::parse(n) {
            Some(Scalar::Bool(b)) if matches!(claim.to_lowercase().as_str(), "true" | "false") => {
                Some((
                    claim.eq_ignore_ascii_case("true") == b,
                    Scalar::Bool(b).repr(),
                ))
            }
            Some(Scalar::Str(ref v)) => Some((claim == v, quote(v))),
            _ if matches!(n.kind(), "integer" | "float")
                && re!(r"^-?\d{1,15}(?:\.\d{1,12})?$").is_match(claim) =>
            {
                let actual = n.text().replace('_', "");
                let normalize = |s: &str| {
                    let (left, right) = s.split_once('.').unwrap_or((s, ""));
                    format!(
                        "{}.{}",
                        left.trim_start_matches('0'),
                        right.trim_end_matches('0')
                    )
                };
                Some((normalize(claim) == normalize(&actual), actual))
            }
            _ => None,
        };
        if let Some((ok, actual)) = result {
            compare(
                a,
                "cli-help-default",
                &subject,
                ok,
                format!(
                    "Help for {subject} says the default is {claim}. Its argument declaration uses {actual}."
                ),
                vec![doc.clone(), site(m.path, n.line(), "parser default")],
                None,
            );
        }
    }
    let Some(c) = re!(r"(?i)\b(?:choices?|one of|allowed values|valid values|supported values|possible values)\s*[:=]?\s*[\[{(]?([\w.-]+(?:\s*[,|/]\s*[\w.-]+)+)[\]})]?[.!]?$").captures(s.trim_end_matches(['.', '!', ' '])) else {
        return;
    };
    let options = call.kw("choices");
    if !matches!(options.kind(), "tuple" | "list" | "set") {
        return;
    }
    let Some(actual) = options
        .children()
        .map(N::string)
        .collect::<Option<Set<_>>>()
    else {
        return;
    };
    if actual.is_empty() {
        return;
    }
    let stated = c[1]
        .split([',', '|', '/'])
        .map(|s| s.trim().to_owned())
        .collect::<Set<_>>();
    let extra = stated
        .difference(&actual)
        .map(|v| quote(v))
        .collect::<Vec<_>>();
    let all = actual
        .iter()
        .map(|v| quote(v))
        .collect::<Vec<_>>()
        .join(", ");
    compare(
        a,
        "cli-help-choices",
        &subject,
        extra.is_empty(),
        format!(
            "Help advertises [{}] for {subject}. The parser lists [{all}].",
            extra.join(", ")
        ),
        vec![doc, site(m.path, options.line(), "allowed values")],
        None,
    );
}
fn shell<'a>(path: &Path, src: &'a str) -> Vec<(usize, &'a str)> {
    let mut rows = vec![];
    if path.extension().is_some_and(|e| e == "html") {
        for c in re!(r"(?is)<code(?:\s[^>]*)?>(.*?)</code>").captures_iter(src) {
            let body = c.get(1).unwrap();
            let start = src[..body.start()].matches('\n').count() + 1;
            rows.extend(
                body.as_str()
                    .lines()
                    .enumerate()
                    .map(|(i, s)| (i + start, s)),
            );
        }
        return rows;
    }
    let mut block = None;
    for (i, s) in src.lines().enumerate() {
        if matches!(s.trim().get(..3), Some("\x60\x60\x60" | "~~~")) {
            block = if block.is_some() {
                None
            } else {
                Some(s.trim()[3..].to_lowercase())
            }
        } else if matches!(
            block.as_deref(),
            Some(
                "" | "shell"
                    | "console"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "shell-session"
                    | "shellscript"
                    | "terminal"
                    | "fish"
                    | "bash-session"
                    | "sh-session"
            )
        ) {
            rows.push((i + 1, s));
        }
    }
    rows
}
struct Entry<'a> {
    name: &'a str,
    file: &'a Path,
    line: usize,
    f: N<'a>,
    flags: Map<String, N<'a>>,
    parser: &'a str,
    parsed: &'a str,
    dynamic: bool,
}
impl<'a> Entry<'a> {
    fn new(name: &'a str, file: &'a Path, line: usize, f: N<'a>) -> Self {
        let mut e = Self {
            name,
            file,
            line,
            f,
            flags: Map::new(),
            parser: "",
            parsed: "",
            dynamic: false,
        };
        for n in f.walk().filter(|n| n.is("call")) {
            if matches!(n.method(), "set_defaults" | "add_subparsers") {
                e.dynamic = true;
            }
            if n.method() != "add_argument" {
                continue;
            }
            if n.keywords().any(|k| k.name().is_empty()) {
                e.dynamic = true;
            }
            for arg in n.args() {
                match arg.string() {
                    Some(flag) if flag.starts_with("--") => {
                        e.flags.insert(flag, n);
                    }
                    None => e.dynamic = true,
                    _ => {}
                }
            }
        }
        for stmt in f
            .body()
            .children()
            .filter(|n| n.is("assignment") && !n.field("type").some())
        {
            let dest = stmt.field("left").id();
            let call = stmt.field("right");
            if call.func().text() == "argparse.ArgumentParser" {
                e.parser = dest;
            }
            if !e.parser.is_empty()
                && call.receiver().id() == e.parser
                && call.method() == "parse_args"
            {
                e.parsed = dest;
            }
        }
        e
    }
    /// Require an opt-in server branch, early return and a printed usage hint.
    fn branch(&self, flag: N) -> Option<(usize, usize)> {
        if self.parsed.is_empty()
            || flag.receiver().id() != self.parser
            || flag.kw("action").string()?.as_str() != "store_true"
            || flag.kw("default").some()
            || flag.kw("dest").some()
            || flag.args().len() != 1
        {
            return None;
        }
        for (i, stmt) in self.f.body().children().enumerate() {
            let cond = stmt.field("condition");
            let body = stmt.field("consequence");
            if !stmt.is("if_statement")
                || cond.field("object").id() != self.parsed
                || cond.field("attribute").id() != "serve"
                || stmt.field("alternative").some()
                || !body
                    .children()
                    .last()
                    .is_some_and(|n| n.is("return_statement"))
            {
                continue;
            }
            let serve = body.children().find(|n| {
                re!(r"^(?:serve(?:_|$)|start_server)")
                    .is_match(n.func().text().rsplit('.').next().unwrap())
            });
            let print = self.f.body().children().skip(i + 1).find(|n| {
                n.func().id() == "print"
                    && n.args()
                        .iter()
                        .any(|a| a.string().is_some_and(|s| s.contains("--serve")))
            });
            if let (Some(s), Some(p)) = (serve, print) {
                return Some((s.line(), p.line()));
            }
        }
        None
    }
    /// Bind documented flags and launch claims to one resolved console entry point.
    fn example(&self, doc: &Path, row: usize, hint: &str, args: &[String], a: &mut Audit) {
        let file = self.file;
        let name = self.name;
        let refs = vec![
            site(doc, row, "command example"),
            site("pyproject.toml", self.line, "console script"),
            site(file, self.f.line(), "entry function"),
        ];
        a.count("cli-entry");
        a.links
            .push(json!({"rule":"cli-entry","subject":name,"evidence":refs}));
        if self.dynamic || self.flags.is_empty() || self.parser.is_empty() {
            return;
        }
        let flags = args
            .iter()
            .map(|s| s.split('=').next().unwrap())
            .filter(|s| *s != "--help" && re!(r"^--[\w-]+$").is_match(s))
            .collect::<Set<_>>();
        for flag in flags {
            a.count("cli-flag");
            let subject = format!("{name} {flag}");
            if let Some(n) = self.flags.get(flag) {
                let mut evidence = refs.clone();
                evidence.push(site(file, n.line(), "argument"));
                a.links
                    .push(json!({"rule":"cli-flag","subject":subject,"evidence":evidence}));
            } else if !self.flags.keys().any(|s| s.starts_with(flag)) {
                a.finding(
                    "cli-flag",
                    subject,
                    format!("Example passes {flag} to {name}. Its entry function has no matching literal argparse option. Check for delegated registration."),
                    refs.clone(),
                    "review",
                    Some(file),
                    None,
                );
            }
        }
        let Some(&flag) = self.flags.get("--serve") else {
            return;
        };
        if !re!(r"(?i)\b(launch|serve|start|open|run|host|listen|visit)\b").is_match(hint)
            || re!(r"(?i)\b(not|never|without|unless|if|after|before)\b").is_match(hint)
            || !re!(r"https?://(?:127\.0\.0\.1|localhost)\b").is_match(hint)
        {
            return;
        }
        let Some((serve, print)) = self.branch(flag) else {
            return;
        };
        a.count("cli-serve");
        if args.iter().any(|s| s.starts_with(['-', '$'])) {
            return;
        }
        let mut evidence = vec![site(doc, row - 1, "launch claim")];
        evidence.extend(refs);
        evidence.extend([
            site(file, flag.line(), "opt-in flag"),
            site(file, serve, "server call"),
            site(file, print, "default output"),
        ]);
        a.finding(
            "cli-serve",
            name,
            format!("The example promises a local web interface but invokes {name} without --serve. The server call is guarded by that flag and the default path prints a usage hint."),
            evidence,
            "review",
            Some(file),
            None,
        );
    }
}
fn examples(doc: &Path, src: &str, entries: &[Entry], a: &mut Audit) {
    let (mut previous, mut first, mut hint, mut continued) = (0, 0, "", String::new());
    for (line, raw) in shell(doc, src) {
        if line != previous + 1 {
            hint = "";
            continued.clear();
        }
        previous = line;
        let s = raw.trim();
        if s.starts_with('#') {
            hint = s;
            continue;
        }
        if continued.is_empty() {
            first = line;
        }
        if let Some(prefix) = s.strip_suffix('\\') {
            continued.push_str(prefix);
            continued.push(' ');
            continue;
        }
        let command = std::mem::take(&mut continued) + s;
        let comment = std::mem::take(&mut hint);
        if command.contains(['|', ';']) || command.contains("&&") {
            continue;
        }
        let Some(words) = shlex::split(command.strip_prefix("$ ").unwrap_or(&command)) else {
            continue;
        };
        let mut words = words.as_slice();
        if words.len() >= 3
            && matches!(words[0].as_str(), "uv" | "poetry" | "pipenv" | "pdm")
            && words[1] == "run"
        {
            words = &words[2..];
        }
        if words.is_empty() {
            continue;
        }
        let entry =
            if words.len() > 1 && re!(r"^(?:python(?:3(?:\.\d+)?)?|py)$").is_match(&words[0]) {
                words = &words[1..];
                let script = words[0]
                    .trim_start_matches("<plugin_dir>/")
                    .trim_start_matches("./");
                entries.iter().rev().find(|e| e.file == Path::new(script))
            } else {
                entries.iter().find(|e| e.name == words[0])
            };
        if let Some(e) = entry {
            let args = &words[1..];
            let end = args.iter().position(|s| s == "--").unwrap_or(args.len());
            e.example(doc, first, comment, &args[..end], a);
        }
    }
}
pub(super) fn check(repo: &Repo, modules: &Map<&Path, Module>, a: &mut Audit) {
    for m in modules
        .values()
        .filter(|m| !m.test && m.source.contains("argparse") && m.source.contains("add_argument"))
    {
        for call in m
            .tree
            .walk()
            .filter(|n| n.is("call") && n.method() == "add_argument")
        {
            help(m, call, a);
        }
    }
    let pyproject = Path::new("pyproject.toml");
    let Some(metadata) = repo.auxiliary.get(pyproject) else {
        return;
    };
    let parsed = toml::from_str::<toml::Table>(metadata);
    let valid = parsed.as_ref().is_ok_and(|t| {
        t.get("project")
            .is_none_or(|p| p.is_table() && p.get("scripts").is_none_or(toml::Value::is_table))
    });
    if !valid {
        a.errors
            .push(json!({"path":pyproject,"error":"invalid project metadata"}));
        return;
    }
    let Ok(table) = parsed else { return };
    let Some(scripts) = table
        .get("project")
        .and_then(|p| p.get("scripts"))
        .and_then(toml::Value::as_table)
    else {
        return;
    };
    let programs = scripts.keys().map(String::as_str).collect();
    for m in modules
        .values()
        .filter(|m| !m.test && m.source.contains("add_parser"))
    {
        choices(repo, m, &programs, a);
    }
    let list = entries(repo);
    if list.is_empty() {
        return;
    }
    let mut resolved = vec![];
    for (name, file, sym, line) in &list {
        let targets = modules
            .get(file.as_path())
            .filter(|m| !m.test)
            .into_iter()
            .flat_map(Module::functions)
            .filter(|n| n.name() == sym)
            .collect::<Vec<_>>();
        if let [f] = targets.as_slice() {
            resolved.push(Entry::new(name, file, *line, *f));
        } else {
            a.skip("unresolved_console_script");
        }
    }
    for (doc, src) in repo
        .files
        .iter()
        .filter(|(p, _)| p.extension().is_some_and(|e| e == "md"))
    {
        examples(doc, src, &resolved, a);
    }
    for doc in [Path::new("index.html"), Path::new("docs/index.html")] {
        if repo.in_scope(doc)
            && repo.root.join(doc).is_file()
            && let Some(src) = repo.read(doc, a)
        {
            examples(doc, &src, &resolved, a);
        }
    }
}
#[test]
fn shell_only() {
    assert_eq!(
        shell(Path::new("guide.md"), "~~~sh\nviewer\n~~~\nviewer"),
        [(2, "viewer")]
    );
}
