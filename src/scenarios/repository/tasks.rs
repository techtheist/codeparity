//! Follow literal shell steps in a single fence. Compare only closed task inventories and explicit counts.
use super::*;
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let mut cache = HashMap::new();
    for (doc, src) in docs(repo) {
        if src.contains(".json)") {
            counts(repo, a, doc, src, &mut cache);
        }
        if src.contains("go build -o ") {
            go(a, doc, src);
        }
        if src.contains("mise run ") {
            mise(repo, a, doc, src);
        }
        let lines: Vec<_> = src.lines().collect();
        let folder = base(doc);
        let mut current = Some(folder.to_owned());
        let mut steps = vec![];
        for (row, line, shell) in contents(src, true, false) {
            if !shell {
                list_count(a, doc, &lines, row, line.trim().trim_matches('*'));
                for m in re!(r"`([^`]+)`").captures_iter(line) {
                    let span = m.get(0).unwrap();
                    if !line[..span.start()].ends_with('`') && !line[span.end()..].starts_with('`')
                    {
                        command(repo, a, doc, row, &m[1], folder, None);
                    }
                }
                continue;
            }
            if line.is_empty() {
                if fence(lines[row - 1]).is_some() {
                    current = Some(
                        if name(folder) == "docs" {
                            parent(folder)
                        } else {
                            folder
                        }
                        .to_owned(),
                    );
                    steps.clear();
                }
                continue;
            }
            let Some(cwd) = &mut current else { continue };
            if let Some(dest) = line.strip_prefix("cd ") {
                let dest = Path::new(dest.trim());
                if !safe(dest) {
                    current = None;
                    continue;
                }
                cwd.push(dest);
                steps.push(site(doc, row, "working directory"));
                continue;
            }
            if line.contains(['$', ';', '&', '|', '<', '>']) {
                current = None;
                continue;
            }
            if let Some(m) = re!(
                r"^(?:python3?|node|bun) (?:[.]/)?([\w./-]+[.](?:py|js|mjs|ts))(?: [\w ./=-]+)?$"
            )
            .captures(line)
            {
                let file = Path::new(&m[1]);
                if !safe(file) {
                    continue;
                }
                let mut target = cwd.join(file);
                if steps.is_empty()
                    && !repo.files.contains_key(&target)
                    && repo.files.contains_key(file)
                {
                    target = file.to_owned();
                }
                let mut refs = vec![site(doc, row, "example")];
                refs.extend_from_slice(&steps);
                let rule = "guide-script-path";
                let subject = path_str(&target);
                if repo.files.contains_key(&target) {
                    a.count(rule);
                    refs.push(site(&target, 1, "script"));
                    link(a, rule, subject, refs);
                } else {
                    let mut others = repo
                        .files
                        .keys()
                        .filter(|p| name(p) == name(file) && p.starts_with(&cwd));
                    if let Some(other) = others.next()
                        && others.next().is_none()
                        && state(repo, &target) == Some(false)
                    {
                        refs.push(site(other, 1, "possible script"));
                        a.count(rule);
                        a.finding(rule,subject,format!("The example runs {} from {}. The only indexed script with that name is {}. Check for generated files.",file.display(),path_str(cwd),other.display()),refs,"review",None,Some((&m[1],path_str(other.strip_prefix(&cwd).unwrap()))));
                    }
                }
            }
            command(repo, a, doc, row, line, cwd, Some(&steps));
        }
    }
}
fn safe(p: &Path) -> bool {
    !p.is_absolute() && p.iter().all(|s| !s.to_string_lossy().starts_with('.'))
}
fn number(n: &str) -> Option<usize> {
    n.parse().ok().or_else(||"zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five".split_whitespace().position(|w|n.eq_ignore_ascii_case(w)))
}
fn list_count(a: &mut Audit, doc: &Path, lines: &[&str], row: usize, s: &str) {
    let Some(m)=re!(r"(?i)^(?:(?:there are|here are|the following|we support|we offer) )?([0-9]{1,4}|zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve) (steps|checks|modes|commands|options|stages|rules|formats|platforms|languages|features|requirements|parameters|arguments|backends|providers)(?: are (?:supported|available|required))?:$").captures(s) else{return};
    let Some(expected) = number(&m[1]) else {
        return;
    };
    let noun = m[2].to_lowercase();
    let first = row + usize::from(lines.get(row).is_some_and(|s| s.trim().is_empty()));
    let mut i = first;
    let item = re!(r"^([-*+]|[0-9]{1,6}[.)])\s+\S");
    let mut marker = None;
    while let Some(raw) = lines.get(i) {
        let Some(entry) = item.captures(raw) else {
            break;
        };
        let kind = entry[1].chars().last();
        if (marker.is_some() && marker != kind) || re!(r"(?i)\.\.\.|…|\betc\b").is_match(raw) {
            return;
        }
        marker = kind;
        i += 1;
    }
    if first == i
        || lines
            .get(i)
            .is_some_and(|s| !s.trim().is_empty() && !s.starts_with('#'))
    {
        return;
    }
    if let Some(s) = lines[i..].iter().find(|s| !s.trim().is_empty())
        && (item.is_match(s)
            || s.starts_with(char::is_whitespace)
            || s.starts_with("<!--")
            || s.starts_with("```")
            || s.starts_with("~~~"))
    {
        return;
    }
    let actual = i - first;
    let rule = "guide-list-count";
    a.count(rule);
    let refs = vec![
        site(doc, row, "claim"),
        site(doc, first + 1, "first item"),
        site(doc, i, "last item"),
    ];
    if expected == actual {
        a.links
            .push(json!({"rule":rule,"subject":noun,"count":actual,"evidence":refs}));
    } else {
        review(
            a,
            rule,
            &format!("{noun}/{expected}/{actual}"),
            format!(
                "The guide announces {expected} {noun}. The following list has {actual} items."
            ),
            refs,
            None,
        );
    }
}
fn command(
    repo: &Repo,
    a: &mut Audit,
    doc: &Path,
    row: usize,
    cmd: &str,
    cwd: &Path,
    steps: Option<&[Value]>,
) {
    let Some(m)=re!(r"^(?:(npm|pnpm|yarn|bun) (?:install|ci|install --(?:immutable|frozen-lockfile)|run ([A-Za-z0-9_][A-Za-z0-9_.:-]*)(?: -- [\w ./=-]+)?)|(make|just) ([A-Za-z0-9_][A-Za-z0-9_.:-]*))$").captures(cmd)else{return};
    let runner = m.get(1).or_else(|| m.get(3)).unwrap().as_str();
    let files: &[&str] = match runner {
        "make" => &["Makefile"],
        "just" => &["justfile", "Justfile"],
        _ => &["package.json"],
    };
    let find = |dir: &Path| {
        files
            .iter()
            .filter_map(|f| repo.auxiliary.get_key_value(&dir.join(f)))
            .collect::<Vec<_>>()
    };
    let mut available = find(cwd);
    if available.is_empty() && steps.is_none() && name(cwd) == "docs" {
        available = find(parent(cwd));
    }
    if available.len() != 1 {
        return;
    }
    let (path, data) = available[0];
    let Some(task) = m.get(2).or_else(|| m.get(4)) else {
        let Some(pin) = repo
            .packages
            .get(path)
            .and_then(|o| o["packageManager"].as_str())
        else {
            return;
        };
        let Some(m) =
            re!(r"^(npm|pnpm|yarn|bun)@[0-9]+(?:[.][0-9]+){1,2}(?:[+][.a-z0-9]+)?$").captures(pin)
        else {
            return;
        };
        let Some(entry) = unique_row(data, re!(r#""packageManager"\s*:"#)) else {
            return;
        };
        let selected = &m[1];
        let rule = "package-manager";
        a.count(rule);
        let refs = vec![
            site(doc, row, "installation command"),
            site(path, entry, "package manager"),
        ];
        if runner == selected {
            link(a, rule, runner, refs);
        } else {
            let replacement = format!("{selected} install");
            a.finding(rule,runner,format!("The guide installs with {runner}. The package declares {selected}. Check whether the project supports both workflows."),refs,"review",Some(path),(cmd==format!("{runner} install")).then_some((cmd,replacement.as_str())));
        }
        return;
    };
    let task = task.as_str();
    let Some((origin, found, closed)) = inventory(repo, path, data, task) else {
        return;
    };
    if found.is_none()
        && (!closed
            || (runner == "npm" && matches!(task, "start" | "env" | "restart" | "stop" | "test")))
    {
        return;
    }
    let rule = if m.get(2).is_some() {
        "package-script"
    } else {
        "build-target"
    };
    a.count(rule);
    let mut refs = vec![site(doc, row, "documented command")];
    refs.extend_from_slice(steps.unwrap_or_default());
    refs.push(site(
        path,
        found.unwrap_or(origin),
        if found.is_some() {
            "task declaration"
        } else {
            "task inventory"
        },
    ));
    if found.is_some() {
        link(a, rule, task, refs);
    } else {
        review(
            a,
            rule,
            &format!("{runner}/{task}"),
            format!(
                "{} does not declare the documented task {task}. Check the working directory and generated tasks.",
                path.display()
            ),
            refs,
            Some(path),
        );
    }
}
fn unique_row(data: &str, p: &regex::Regex) -> Option<usize> {
    let mut rows = numbered(data).filter(|(_, s)| p.is_match(s));
    let (row, _) = rows.next()?;
    rows.next().is_none().then_some(row)
}
fn inventory(
    repo: &Repo,
    path: &Path,
    data: &str,
    task: &str,
) -> Option<(usize, Option<usize>, bool)> {
    if name(path) == "package.json" {
        let scripts = repo.packages.get(path)?["scripts"].as_object()?;
        let row = unique_row(data, re!(r#""scripts"\s*:"#))?;
        return scripts.values().all(Value::is_string).then_some((
            row,
            scripts.contains_key(task).then_some(row),
            true,
        ));
    }
    let make = name(path) == "Makefile";
    let mut names = HashMap::new();
    let mut closed = true;
    for (i, line) in numbered(data) {
        if line.trim().is_empty() || line.starts_with(['#', '\t', ' ']) {
            continue;
        }
        if re!(r"\$|%|\\$|^(?:-?include|sinclude|import\??|mod|alias|if\w*|define)\b")
            .is_match(line)
        {
            closed = false;
        }
        if make {
            if let Some(m) = re!(r"^([\w.-]+(?: +[\w.-]+)*)\s*:(?:[^=:]|$)").captures(line) {
                for key in m
                    .get(1)?
                    .as_str()
                    .split_whitespace()
                    .filter(|s| !s.starts_with('.'))
                {
                    names.insert(key, i);
                }
            }
        } else if let Some(m) = re!(r"^@?([\w-]+)(?: +[\w-]+)*\s*:(?:[^=]|$)").captures(line) {
            names.insert(m.get(1)?.as_str(), i);
        } else if line.contains(':') {
            closed = false;
        }
    }
    Some((*names.values().min()?, names.get(task).copied(), closed))
}
fn go(a: &mut Audit, path: &Path, src: &str) {
    let mut shell = None;
    let mut built = None;
    for (row, raw) in numbered(src) {
        if raw.trim().starts_with("```") || raw.trim().starts_with("~~~") {
            shell = if shell.is_some() {
                None
            } else {
                Some(raw.trim()[3..].to_lowercase())
            };
            continue;
        }
        if !matches!(
            shell.as_deref(),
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
            continue;
        }
        let cmd = raw.trim().strip_prefix("$ ").unwrap_or(raw.trim());
        if let Some((line, output, stem)) = built
            && row == line + 1
            && let Some(m) = re!(r"^\./([\w.-]+)(?: +[^;&|<>]*)?$").captures(cmd)
            && (&m[1] == output || &m[1] == stem)
        {
            let refs = vec![
                site(path, row - 1, "build output"),
                site(path, row, "invocation"),
            ];
            let rule = "go-build-example";
            a.count(rule);
            if &m[1] == output {
                link(a, rule, output, refs);
            } else {
                review(
                    a,
                    rule,
                    output,
                    format!(
                        "Go builds ./{output} but the next command invokes ./{stem}. Check which executable the example should use."
                    ),
                    refs,
                    None,
                );
            }
        }
        built = re!(r"^go build -o (?:\./)?([\w-]+) (?:\./)?([\w-]+)\.go$")
            .captures(cmd)
            .map(|m| (row, m.get(1).unwrap().as_str(), m.get(2).unwrap().as_str()));
    }
}
#[test]
fn mixed_lists_abstain() {
    let mut a = Audit::default();
    list_count(
        &mut a,
        Path::new("README.md"),
        &["Four modes:", "- A", "* B"],
        1,
        "Four modes:",
    );
    assert!(a.checks.is_empty());
}

// A description must name the task or immediately follow a single-command fence.
fn mise(repo: &Repo, a: &mut Audit, doc: &Path, src: &str) {
    let rows: Vec<_> = src.lines().collect();
    let mut claims = vec![];
    for (i, s) in prose(src) {
        if let Some(m)=re!(r"^(?:[-*] )?`mise run ([\w:-]+)` (?:[-–—] [^()]*\(|)(?:via|uses|using) (tox|nox)\)?\.?$").captures(s.trim()){claims.push((m[1].to_owned(),i,i,m[2].to_owned(),None))}
        let Some(m)=re!(r"(?i)^(?:> )?(?:This|It) runs (?:the )?(?:Python )?(?:test suite|tests) (?:across|on|for) (?:all )?(?:supported )?Python versions \((3\.\d+)\s*[-–]\s*(3\.\d+)\) (?:using|via) `?(tox|nox)`?\.$").captures(s.trim())else{continue};
        let mut end = i - 1;
        if end > 0 && matches!(rows[end - 1].trim(), "> [!INFO]" | "> [!NOTE]") {
            end -= 1;
        }
        if end > 0 && rows[end - 1].trim().is_empty() {
            end -= 1;
        }
        if end >= 3
            && matches!(rows[end - 3], "```" | "```sh" | "```bash" | "```shell")
            && rows[end - 1] == "```"
            && let Some(cmd) = re!(r"^mise run ([\w:-]+)$").captures(rows[end - 2])
        {
            claims.push((
                cmd[1].to_owned(),
                i,
                end - 1,
                m[3].to_lowercase(),
                (m[1] != m[2]).then(|| format!("{}-{}", &m[1], &m[2])),
            ));
        }
    }
    if claims.is_empty() {
        return;
    }
    let path = parent(doc).join("mise.toml");
    let Some(data) = repo.read(&path, a) else {
        return;
    };
    let Ok(config) = data.parse::<toml::Table>() else {
        return;
    };
    let mut section = None;
    let mut runs = HashMap::<_, Vec<_>>::new();
    for (n, raw) in numbered(&data) {
        let line = raw.trim();
        if line.starts_with('[') {
            section = re!(r#"^\[tasks\.(?:["']([\w:-]+)["']|([\w:-]+))\]$"#)
                .captures(line)
                .map(|m| m.get(1).or_else(|| m.get(2)).unwrap().as_str());
            continue;
        }
        let Some(key) = section else { continue };
        let Some(cmd) = config
            .get("tasks")
            .and_then(|o| o.get(key))
            .and_then(|o| o.get("run"))
            .and_then(toml::Value::as_str)
        else {
            continue;
        };
        let Some(v) = line
            .strip_prefix("run")
            .and_then(|s| s.trim_start().strip_prefix('='))
            .map(str::trim)
        else {
            continue;
        };
        if v != format!("'{cmd}'") && v != format!("\"{cmd}\"") {
            continue;
        }
        if let Some(m) = re!(r"^(?:uv run )?(nox -s|tox -e) [\w-]+(?: -p (3\.\d+))?$").captures(cmd)
            && (m.get(2).is_none() || &m[1] == "nox -s")
        {
            runs.entry(key).or_default().push((
                n,
                &m.get(1).unwrap().as_str()[..3],
                m.get(2).map(|v| v.as_str()),
            ));
        }
    }
    for (task, row, command, runner, versions) in claims {
        let Some(&[(n, selected, version)]) = runs.get(task.as_str()).map(Vec::as_slice) else {
            continue;
        };
        let mut refs = vec![
            site(doc, row, "task description"),
            site(&path, n, "task command"),
        ];
        if command != row {
            refs.push(site(doc, command, "documented invocation"));
        }
        for (rule, what, values) in [
            (
                "mise-test-runner",
                "the test runner",
                Some((runner.as_str(), selected)),
            ),
            (
                "mise-python-versions",
                "Python versions",
                versions.as_deref().zip(version),
            ),
        ] {
            let Some((stated, selected)) = values else {
                continue;
            };
            a.count(rule);
            if stated == selected {
                link(a, rule, &task, refs.clone());
            } else {
                a.finding(rule,&task,format!("For {task}, the guide specifies {stated} for {what}. The mise command selects {selected}."),refs.clone(),"disagreement",None,None);
            }
        }
    }
}
// Compare one named collection in exactly one local JSON object per sentence.
fn counts(
    repo: &Repo,
    a: &mut Audit,
    doc: &Path,
    src: &str,
    cache: &mut HashMap<PathBuf, Option<(String, Value)>>,
) {
    let pattern = re!(r"\]\(([-./\w]+\.json)\)");
    for (row, text) in numbered(src).filter(|(_, s)| s.contains(".json)")) {
        let mut start = 0;
        for end in re!(r"[.!?]\s+")
            .find_iter(text)
            .map(|m| m.end())
            .chain([text.len()])
        {
            let sentence = &text[start..end];
            start = end;
            let mut links = pattern.captures_iter(sentence);
            let Some(m) = links.next() else { continue };
            let target = parent(doc).join(&m[1]);
            if links.next().is_some() || !safe(&target) || target.iter().any(|s| s == "data") {
                continue;
            }
            let Some((data, obj)) = cache.entry(target.clone()).or_insert_with(|| {
                let data = repo.read(&target, a)?;
                match serde_json::from_str::<Value>(&data) {
                    Ok(o) if o.is_object() => Some((data, o)),
                    Ok(_) => None,
                    Err(_) => {
                        a.errors.push(json!({"path":target,"error":"invalid JSON"}));
                        None
                    }
                }
            }) else {
                continue;
            };
            let plain = pattern.replace_all(sentence, "");
            for m in re!(r"(?i)(\d{1,9}|zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty(?:-one|-two|-three|-four|-five)?) +([a-zA-Z_]\w*)\b").captures_iter(&plain){
 if plain[..m.get(0).unwrap().start()].ends_with(|c:char|c.is_alphanumeric()||"_.-".contains(c)){continue}
 let Some(stated)=number(&m[1])else{continue};
 let key=&m[2];let actual=match &obj[key]{Value::Array(v)=>v.len(),Value::Object(v)=>v.len(),_=>continue};
 let quoted=format!("\"{key}\"");
 let line=numbered(data).find(|(_,s)|s.trim_start().strip_prefix(&quoted).is_some_and(|s|s.trim_start().starts_with(':'))).map_or(1,|x|x.0);
 let refs=vec![site(doc,row,"documentation"),site(&target,line,"collection")];let rule="linked-count";a.count(rule);
 if stated==actual{a.links.push(json!({"rule":rule,"subject":key,"count":actual,"evidence":refs}))}
 else{a.finding(rule,format!("{}/{key}",target.display()),format!("Documentation says {stated} {key}. The linked JSON contains {actual}."),refs,"disagreement",None,None)}
 }
        }
    }
}
