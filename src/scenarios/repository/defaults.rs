//! Compare unconditional defaults after matching owner, field, units and type. Ignore ambiguous definitions.
use super::*;
const ENV: &str = "env-default";
const FLAG: &str = "go-flag-default";
const DURATION: &str = "scenario-duration";
pub(super) fn table(src: &str) -> Vec<(&'static str, usize, &str, &str)> {
    let mut out = vec![];
    let mut column = None;
    let mut owner = String::new();
    for (i, s) in prose(src) {
        if !s.starts_with('|') {
            column = None;
            continue;
        }
        let cells: Vec<_> = s
            .trim()
            .trim_matches('|')
            .split('|')
            .map(|s| s.trim().trim_matches('`'))
            .collect();
        let key = cells[0];
        let title = key.to_lowercase();
        if matches!(
            title.as_str(),
            "option"
                | "flag"
                | "argument"
                | "switch"
                | "variable"
                | "name"
                | "key"
                | "environment variable"
                | "env"
                | "env var"
                | "environment"
                | "setting"
        ) {
            owner = title;
            column = cells.iter().position(|s| {
                matches!(
                    s.to_lowercase().as_str(),
                    "default" | "default value" | "fallback" | "fallback value" | "initial value"
                )
            });
            continue;
        }
        let Some(raw) = column.and_then(|j| cells.get(j)) else {
            continue;
        };
        if re!(r"(?i)\b(if|when|unless|since|formerly|only|until|previously|except|on|for)\b")
            .is_match(raw)
        {
            continue;
        }
        let val = &raw[..re!(r" +\([^()]+\)$")
            .find(raw)
            .map_or(raw.len(), |m| m.start())];
        if val.is_empty()
            || matches!(
                val.to_lowercase().trim_matches(['(', ')']),
                "required" | "mandatory" | "n/a" | "-" | "varies"
            )
        {
            continue;
        }
        if matches!(
            owner.as_str(),
            "option" | "flag" | "argument" | "switch" | "name"
        ) && re!(r"^--?[\w-]+$").is_match(key)
        {
            out.push((FLAG, i, key.trim_start_matches('-'), val));
        } else if !matches!(owner.as_str(), "option" | "flag" | "argument" | "switch")
            && re!(r"^[A-Z][A-Z0-9_]+$").is_match(key)
        {
            out.push((ENV, i, key, val));
        }
    }
    out
}
fn unit(word: &str) -> &str {
    match word.trim_end_matches('s') {
        "second" => "s",
        "minute" => "m",
        "hour" => "h",
        "millisecond" => "ms",
        "microsecond" => "us",
        "nanosecond" => "ns",
        "day" => "d",
        "week" => "w",
        _ => word,
    }
}
// Keep the decimal exponent separate from the coefficient. No floating-point rounding.
pub(super) fn quantity(raw: &str) -> (&'static str, String) {
    if matches!(raw, "true" | "false") {
        return ("boolean", raw.to_owned());
    }
    let Some(m)=re!(r"^(-?[0-9]{1,20})(?:\.([0-9]{1,12}))?\s*(ns|us|µs|ms|s|m|h|d|w|B|KiB|MiB|GiB|TiB|kB|MB|GB|TB)?$").captures(raw)else{return ("string",raw.to_owned())};
    let (kind, scale, mut exp): (&str, i128, i32) = match m.get(3).map_or("", |s| s.as_str()) {
        "ns" => ("time", 1, -6),
        "us" | "µs" => ("time", 1, -3),
        "ms" => ("time", 1, 0),
        "s" => ("time", 1, 3),
        "m" => ("time", 6, 4),
        "h" => ("time", 36, 5),
        "d" => ("time", 864, 5),
        "w" => ("time", 6048, 5),
        "B" => ("bytes", 1, 0),
        "KiB" => ("bytes", 1024, 0),
        "MiB" => ("bytes", 1024_i128.pow(2), 0),
        "GiB" => ("bytes", 1024_i128.pow(3), 0),
        "TiB" => ("bytes", 1024_i128.pow(4), 0),
        "kB" => ("bytes", 1, 3),
        "MB" => ("bytes", 1, 6),
        "GB" => ("bytes", 1, 9),
        "TB" => ("bytes", 1, 12),
        _ => ("number", 1, 0),
    };
    let fraction = m.get(2).map_or("", |s| s.as_str());
    exp -= fraction.len() as i32;
    let mut num = format!("{}{fraction}", &m[1]).parse::<i128>().unwrap();
    if num == 0 {
        return (kind, "0".into());
    }
    while num % 10 == 0 {
        num /= 10;
        exp += 1;
    }
    let Some(mut num) = num.checked_mul(scale) else {
        return ("string", raw.to_owned());
    };
    while num % 10 == 0 {
        num /= 10;
        exp += 1;
    }
    (kind, format!("{num}e{exp}"))
}
type Key<'a> = (&'static str, &'a Path, &'a str);
type Rows<'a> = BTreeMap<Key<'a>, Vec<(&'a Path, usize, String)>>;
#[derive(Default)]
struct Index<'a> {
    values: BTreeMap<Key<'a>, Vec<(&'a str, Value, &'a str)>>,
    constants: HashMap<(&'a Path, &'a str), Vec<(&'a str, Value)>>,
}
fn subject(rule: &str, owner: &Path, name: &str) -> String {
    match rule {
        FLAG => format!("-{name}"),
        DURATION => format!("{} duration", owner.display()),
        _ => name.to_owned(),
    }
}
fn compare_docs(a: &mut Audit, tables: Rows<'_>) {
    for ((family, dir, key), rows) in tables {
        let [(doc, i, x), (other, j, y)] = rows.as_slice() else {
            continue;
        };
        let (left, right) = (quantity(x), quantity(y));
        if doc == other || left.0 == "string" || left.0 != right.0 {
            continue;
        }
        let rule = "document-default";
        let subject = subject(family, dir, key);
        let refs = vec![
            site(doc, *i, "documented default"),
            site(other, *j, "documented default"),
        ];
        a.count(rule);
        if left == right {
            link(a, rule, &subject, refs);
        } else {
            review(
                a,
                rule,
                &subject,
                format!(
                    "Two guides list {subject} defaults of {x} and {y}. Check versions and deployment scope."
                ),
                refs,
                None,
            );
        }
    }
}
fn quoted(s: &str) -> String {
    let v = s.chars().take(96).collect::<String>();
    if v.contains('\'') && !v.contains('"') {
        format!("\"{v}\"")
    } else {
        format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}
fn compare(a: &mut Audit, claims: Rows<'_>, index: Index<'_>) {
    for (key @ (rule, owner, name), rows) in claims {
        let [(doc, line, claim)] = rows.as_slice() else {
            continue;
        };
        let Some([(v, r, kind)]) = index.values.get(&key).map(Vec::as_slice) else {
            continue;
        };
        let claim = claim.trim_matches('"');
        let mut value = v.to_string();
        let mut refs = vec![site(doc, *line, "documented default"), r.clone()];
        let subject = subject(rule, owner, name);
        let mut detail = String::new();
        let equal = if rule == FLAG {
            if let Some([(constant, origin)]) = index.constants.get(&(owner, *v)).map(Vec::as_slice)
            {
                detail = format!(" via {v}");
                value = constant.to_string();
                refs.push(origin.clone());
            }
            if *kind == "String" {
                if !re!(r#"^(?:"[^"\\]*"|`[^`]*`)$"#).is_match(&value) {
                    continue;
                }
                value = value[1..value.len() - 1].to_string();
                claim == value
            } else {
                let expected = match *kind {
                    "Duration" => {
                        let Some(m)=re!(r"^(\d+)\s*\*\s*time\.(Second|Minute|Millisecond|Hour|Microsecond|Nanosecond)$").captures(&value)else{continue};
                        value = format!("{}{}", &m[1], unit(&m[2].to_lowercase()));
                        "time"
                    }
                    "Bool" => "boolean",
                    _ => "number",
                };
                let (left, right) = (quantity(claim), quantity(&value));
                if left.0 != expected || right.0 != expected {
                    continue;
                }
                left == right
            }
        } else {
            if rule == DURATION {
                detail = " with DURATION unset".into();
            }
            let (left, right) = (quantity(claim), quantity(&value));
            if left.0 == "string" || left.0 != right.0 {
                continue;
            }
            left == right
        };
        a.count(rule);
        if equal {
            link(a, rule, &subject, refs);
        } else {
            a.finding(
                rule,
                &subject,
                format!(
                    "{subject} has documented default {}. The implementation sets {}{detail}.",
                    quoted(claim),
                    quoted(&value)
                ),
                refs,
                "disagreement",
                None,
                None,
            );
        }
    }
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let mut tables = Rows::new();
    let mut claims = Rows::new();
    let mut index = Index::default();
    for (p, s) in
        docs(repo).filter(|(p, _)| instruction(p) || name(p).eq_ignore_ascii_case("readme.md"))
    {
        for (rule, i, key, val) in table(s) {
            let entry = (rule, parent(p), key);
            tables
                .entry(entry)
                .or_default()
                .push((p, i, val.to_owned()));
            if !instruction(p) {
                claims
                    .entry(entry)
                    .or_default()
                    .push((p, i, val.to_owned()));
            }
        }
        if instruction(p) {
            continue;
        }
        let mut script = None;
        for (i, line) in prose(s) {
            if line.starts_with('#'){
 let mut matches=re!(r"`((?:[\w.-]+/)*[\w.-]+\.(?:js|ts|mjs))`").captures_iter(line);
 script=matches.next().and_then(|m|{
 if matches.next().is_some()||historical(line){return None}
 let f=Path::new(&m[1]);
 let mut paths=repo.files.keys().filter(|x|name(x)==name(f)&&x.starts_with(parent(p))&&(f.components().count()==1||**x==parent(p).join(f)));
 let found=paths.next()?;paths.next().is_none().then_some(found.as_path())
 });
 }else if let Some(file)=script&&let Some(m)=re!(r"(?i)^\s*(?:[-*]\s*)?Default(?: duration)?\s*:\s*(?:\d+ VUs? for )?(\d+(?:\.\d+)?)\s*((?:second|minute|hour|millisecond|microsecond|nanosecond|day|week)s?|ns|us|µs|ms|s|m|h|d|w)\b\s*(?:\.|with ramp up/down|\((?:quick|short|initial|basic|standard) (?:validation|check|test|run)\))?\s*$").captures(&line.replace(['*','`'],"")){
 claims.entry((DURATION,file,"duration")).or_default().push((p,i,format!("{}{}",&m[1],unit(&m[2].to_lowercase()))));
 }
        }
    }
    compare_docs(a, tables);
    for (p, s, root) in sources(repo) {
        match ext(p) {
            "go" if !name(p).ends_with("_test.go") => go(&mut index, a, p, s, root),
            "ts" | "js" | "mjs" if s.contains("__ENV.DURATION") || s.contains("process.env.") => {
                js(&mut index, a, p, s, root);
            }
            "py" if s.contains("os.")
                && children(root).iter().any(|n| {
                    n.kind() == "import_statement"
                        && n.children_by_field_name("name", &mut n.walk())
                            .any(|x| text(x, s) == "os")
                }) =>
            {
                for stmt in children(root) {
                    let Some(call) = stmt
                        .named_child(0)
                        .filter(|x| x.kind() == "assignment")
                        .and_then(|x| field(x, "right"))
                        .filter(|x| x.kind() == "call")
                    else {
                        continue;
                    };
                    if !matches!(value(call, "function", s), "os.getenv" | "os.environ.get") {
                        continue;
                    }
                    if let Some(args) = field(call, "arguments")
                        && let &[key, val] = children(args).as_slice()
                        && let Some(key) = literal(key, s)
                        && let Some(val) = literal(val, s)
                    {
                        index
                            .values
                            .entry((ENV, parent(p), key))
                            .or_default()
                            .push((val, site(p, row(call), "environment fallback"), ""));
                    }
                }
            }
            _ => (),
        }
    }
    compare(a, claims, index);
    super::rust_defaults::check(repo, a);
}
pub(super) fn literal<'a>(n: Node<'_>, s: &'a str) -> Option<&'a str> {
    let v = text(n, s);
    if n.kind() == "string" && v.len() >= 2 && v.starts_with(['\'', '"']) && !v.contains('\\') {
        Some(&v[1..v.len() - 1])
    } else {
        None
    }
}
fn go<'a>(index: &mut Index<'a>, a: &mut Audit, p: &'a Path, s: &'a str, root: Node<'_>) {
    if !children(root).iter().any(|n| {
        n.kind() == "package_clause" && n.named_child(0).is_some_and(|x| text(x, s) == "main")
    }) {
        return;
    }
    let all = nodes(root);
    let flag = all
        .iter()
        .any(|n| n.kind() == "import_spec" && text(*n, s) == "\"flag\"");
    for n in all {
        if n.kind() == "const_spec" && n.parent().and_then(|x| x.parent()) == Some(root) {
            index
                .constants
                .entry((parent(p), value(n, "name", s)))
                .or_default()
                .push((value(n, "value", s), site(p, row(n), "constant")));
        }
        if !flag || n.kind() != "call_expression" {
            continue;
        }
        let Some(m) = re!(r"^flag\.(Int|Int64|Uint|Uint64|Bool|Float64|String|Duration)(Var)?$")
            .captures(value(n, "function", s))
        else {
            continue;
        };
        let Some(args) = field(n, "arguments").map(children) else {
            continue;
        };
        if args.len() != 3 + usize::from(m.get(2).is_some()) {
            continue;
        }
        let [key, default, help] = &args[args.len() - 3..] else {
            continue;
        };
        let key = text(*key, s);
        if !re!(r#"^"[\w-]+"$"#).is_match(key) {
            continue;
        }
        let key = key.trim_matches('"');
        let val = text(*default, s);
        let kind = m.get(1).unwrap().as_str();
        index
            .values
            .entry((FLAG, parent(p), key))
            .or_default()
            .push((val, site(p, row(n), "flag declaration"), kind));
        let raw = text(*help, s);
        if !re!(r#"^(?:"[^"\\\n]{1,512}"|`[^`\n]{1,512}`)$"#).is_match(raw)||re!(r"(?i)\b(?:previously|formerly|deprecated|legacy|until|on windows|on linux|unless|if|when|except)\b").is_match(raw){continue}
        let mut defaults=re!(r#"(?i)[(\[](?:default(?: value)?|fallback)(?:\s*[:=]\s*|\s+(?:is |of |to )?)(['"]?)([\w.-]+)(['"]?)[)\]]"#).captures_iter(raw);
        let Some(hit) = defaults.next() else { continue };
        if defaults.next().is_some() || hit[1] != hit[3] || hit[2].len() > 60 {
            continue;
        }
        let stated = &hit[2];
        let (actual, equal) = match kind {
            "String" if re!(r#"^(?:"[^"\\]*"|`[^`]*`)$"#).is_match(val) => {
                let x = &val[1..val.len() - 1];
                (quoted(x), x == stated)
            }
            "Bool"
                if matches!(val, "true" | "false")
                    && matches!(stated.to_lowercase().as_str(), "true" | "false") =>
            {
                (
                    (if val == "true" { "True" } else { "False" }).to_owned(),
                    val.eq_ignore_ascii_case(stated),
                )
            }
            "Int" | "Int64" | "Uint" | "Uint64"
                if re!(r"^(?:0|[1-9]\d{0,15})$").is_match(val)
                    && re!(r"^-?\d{1,15}(?:\.\d{1,12})?$").is_match(stated) =>
            {
                (val.to_owned(), quantity(val) == quantity(stated))
            }
            _ => continue,
        };
        let rule = "go-help-default";
        let subject = format!("-{key}");
        a.count(rule);
        let refs = vec![
            site(p, row(*help), "flag help"),
            site(p, row(n), "flag registration"),
        ];
        if equal {
            link(a, rule, &subject, refs);
        } else {
            a.finding(rule,&subject,format!("Help for {subject} says the default is {stated}. Its argument declaration uses {actual}."),refs,"disagreement",None,None);
        }
    }
}
fn properties<'a, 'b>(n: Node<'a>, s: &'b str) -> Option<HashMap<&'b str, Node<'a>>> {
    if n.kind() != "object" {
        return None;
    }
    let mut out = HashMap::new();
    for prop in children(n) {
        let key = value(prop, "key", s).trim_matches(['\'', '"']);
        if prop.kind() != "pair"
            || key.is_empty()
            || key.starts_with('[')
            || out.insert(key, field(prop, "value")?).is_some()
        {
            return None;
        }
    }
    Some(out)
}
fn fallback<'a>(n: Node<'_>, s: &'a str) -> Option<(&'a str, &'a str)> {
    let v = field(n, "right")?;
    let raw = text(v, s);
    if n.kind() != "binary_expression"
        || !matches!(value(n, "operator", s), "||" | "??")
        || !matches!(v.kind(), "string" | "number" | "true" | "false")
        || raw.contains('\\')
    {
        return None;
    }
    Some((value(n, "left", s), raw.trim_matches(['\'', '"'])))
}
fn js<'a>(index: &mut Index<'a>, a: &mut Audit, p: &'a Path, s: &'a str, root: Node<'_>) {
    let mut logs = vec![];
    let key = (DURATION, p, "duration");
    for stmt in children(root) {
        let exported = stmt.kind() == "export_statement";
        let decl = if exported {
            let Some(d) = field(stmt, "declaration") else {
                continue;
            };
            d
        } else {
            stmt
        };
        if exported
            && decl.kind() == "function_declaration"
            && value(decl, "name", s) == "setup"
            && let Some(body) = field(decl, "body")
        {
            for expr in children(body)
                .into_iter()
                .filter(|x| x.kind() == "expression_statement")
            {
                let Some(call) = expr
                    .named_child(0)
                    .filter(|c| c.kind() == "call_expression")
                else {
                    continue;
                };
                if !matches!(
                    value(call, "function", s),
                    "console.log" | "console.info" | "console.debug" | "console.warn"
                ) {
                    continue;
                }
                for arg in field(call, "arguments")
                    .into_iter()
                    .flat_map(children)
                    .filter(|v| v.kind() == "template_string")
                {
                    for sub in children(arg)
                        .into_iter()
                        .filter(|v| v.kind() == "template_substitution")
                    {
                        if sub
                            .prev_named_sibling()
                            .is_some_and(|x| re!(r"(?i)\bduration\s*[:=]\s*$").is_match(text(x, s)))
                            && let Some(v) = sub.named_child(0)
                            && let Some(("__ENV.DURATION", val)) = fallback(v, s)
                            && quantity(val).0 == "time"
                        {
                            logs.push((row(v), val));
                        }
                    }
                }
            }
        }
        if decl.kind() != "lexical_declaration" {
            continue;
        }
        for item in children(decl) {
            let Some(node) = field(item, "value") else {
                continue;
            };
            if let Some((left, val)) = fallback(node, s)
                && let Some(k) = left
                    .strip_prefix("process.env.")
                    .filter(|x| re!(r"^[A-Z][A-Z0-9_]+$").is_match(x))
            {
                index.values.entry((ENV, parent(p), k)).or_default().push((
                    val,
                    site(p, row(node), "environment fallback"),
                    "",
                ));
            }
            if !exported || value(item, "name", s) != "options" {
                continue;
            }
            let Some(opts) = properties(node, s) else {
                continue;
            };
            if opts.contains_key("scenarios")
                || (opts.contains_key("duration") && opts.contains_key("stages"))
            {
                continue;
            }
            let durations = match opts.get("stages") {
                None => opts.get("duration").copied().into_iter().collect(),
                Some(stages) if stages.kind() == "array" => {
                    let Some(v) = children(*stages)
                        .into_iter()
                        .map(|n| properties(n, s)?.get("duration").copied())
                        .collect::<Option<Vec<_>>>()
                    else {
                        continue;
                    };
                    v
                }
                _ => continue,
            };
            for d in durations {
                if let Some(("__ENV.DURATION", val)) = fallback(d, s)
                    && quantity(val).0 == "time"
                {
                    index.values.entry(key).or_default().push((
                        val,
                        site(p, row(d), "duration fallback"),
                        "",
                    ));
                }
            }
        }
    }
    if let Some([(val, origin, _)]) = index.values.get(&key).map(Vec::as_slice) {
        for (i, logged) in logs {
            let rule = "scenario-status-default";
            a.count(rule);
            let refs = vec![site(p, i, "setup log"), origin.clone()];
            if quantity(val) == quantity(logged) {
                link(a, rule, "DURATION", refs);
            } else {
                a.finding(rule,"DURATION",format!("With DURATION unset, setup reports {logged} but the execution options specify {val}."),refs,"disagreement",None,None);
            }
        }
    }
}
#[test]
fn dimensions_are_distinct() {
    assert_eq!(quantity("1.5s"), quantity("1500ms"));
    assert_eq!(quantity("2KiB"), quantity("2048B"));
    assert_ne!(quantity("1s"), quantity("1000"));
}
