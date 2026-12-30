//! Compare instructions within the same scope. Ignore ambiguous commands, conditional steps and matrices.
use super::*;
use references::{code, local, prior};
fn facts(cmd: &str) -> Vec<(&str, String)> {
    if let Some(m) =
        re!(r"^(pnpm|npm|yarn|bun)(?: (?:install|ci)(?: --(?:immutable|frozen-lockfile))?)?$")
            .captures(cmd)
    {
        return vec![("manager", m[1].to_owned())];
    }
    if let Some(m) =
        re!(r"^(pnpm|npm|yarn|bun) (?:run )?(build|test|lint|check|typecheck|format)(?::[\w-]+)?$")
            .captures(cmd)
    {
        return vec![
            ("manager", m[1].to_owned()),
            (m.get(2).unwrap().as_str(), cmd.replace(" run ", " ")),
        ];
    }
    if let Some(m) =
        re!(r"^(?:make|just|cargo|go) (build|test|lint|check|typecheck|format)(?: [.]\/\.\.\.)?$")
            .captures(cmd)
    {
        return vec![(m.get(1).unwrap().as_str(), cmd.to_owned())];
    }
    if re!(r"^(?:(?:uv run|poetry run|python -m) )?pytest(?: -q)?$").is_match(cmd) {
        return vec![("test", cmd.to_owned())];
    }
    vec![]
}
fn workflow(src: &str) -> Vec<(usize, &str)> {
    let mut out = vec![];
    if re!(r"(?m)^\s*(?:-\s*)?(?:working-directory|matrix|container|if)\s*:").is_match(src) {
        return out;
    }
    let lines: Vec<_> = src.lines().collect();
    let (mut steps, mut item) = (None, None);
    for (i, line) in numbered(src) {
        let s = line.trim_start();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let depth = line.len() - s.len();
        if s == "steps:" {
            steps = Some(depth);
            item = None;
            continue;
        }
        let Some(start) = steps else { continue };
        if depth < start || (depth == start && !s.starts_with("- ")) {
            steps = None;
            item = None;
            continue;
        }
        if s.starts_with("- ") && item.is_none_or(|d| depth <= d) {
            item = Some(depth);
        }
        let Some(d) = item else { continue };
        if line.find("run:") != Some(d + 2) {
            continue;
        }
        let Some(m) = re!(r"^ +(?:- +)?run:\s*(.+)$").captures(line) else {
            continue;
        };
        let cmd = m.get(1).unwrap().as_str().trim();
        if matches!(cmd, "|" | "|-") {
            let last = out.len();
            for (index, sub) in lines.iter().enumerate().skip(i) {
                if sub.trim().is_empty() {
                    continue;
                }
                if sub.len() - sub.trim_start().len() <= d + 2 {
                    break;
                }
                if sub.trim_start().starts_with('#') {
                    continue;
                }
                if re!(r"[$;&|<>\\]|\b(?:cd|pushd|popd|if|else|fi)\b").is_match(sub) {
                    out.truncate(last);
                    break;
                }
                out.push((index + 1, sub.trim()));
            }
        } else {
            out.push((i, cmd.trim_matches(['\'', '"'])));
        }
    }
    out
}
fn check_scope(repo: &Repo, a: &mut Audit, p: &Path, header: &str) {
    if !a.errors.is_empty()
        || !repo
            .scope_files
            .iter()
            .any(|f| !matches!(ext(f), "md" | "mdc"))
    {
        return;
    }
    let mut fields = re!(r"(?m)^globs?:[ \t]*(.+)$").captures_iter(header);
    let Some(m) = fields.next() else { return };
    if fields.next().is_some() {
        return;
    }
    let value = m[1].trim();
    let value = value
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .unwrap_or(value);
    for (i, pat) in value.split(',').enumerate() {
        let pat = pat.trim().trim_matches(['\'', '"']);
        let pat = pat.strip_prefix("./").unwrap_or(pat);
        if i >= 16
            || pat.chars().count() > 180
            || !re!(r"^[\w*/.?-]+$").is_match(pat)
            || pat.starts_with('/')
            || pat
                .split('/')
                .any(|part| part.starts_with('.') || (part.contains("**") && part != "**"))
        {
            return;
        }
        let pat = if pat.contains('/') {
            pat.to_owned()
        } else {
            format!("**/{pat}")
        };
        let Ok(glob) = globset::GlobBuilder::new(&pat)
            .literal_separator(true)
            .build()
        else {
            return;
        };
        let matcher = glob.compile_matcher();
        if repo.scope_files.iter().any(|f| matcher.is_match(f)) {
            return;
        }
    }
    let rule = "agent-empty-glob";
    a.count(rule);
    let row = header[..m.get(0).unwrap().start()].matches('\n').count() + 2;
    review(
        a,
        rule,
        value,
        format!("No scanned file matches {value}. Check ignored and generated paths."),
        vec![site(p, row, "agent scope")],
        None,
    );
}
type Permissions<'a> = BTreeMap<(&'a Path, String), [Vec<Value>; 2]>;
fn guidance<'a>(
    repo: &Repo,
    a: &mut Audit,
    p: &Path,
    src: &str,
    folder: &'a Path,
    access: &mut Permissions<'a>,
) {
    let lines = re!(r"(?im)^([-*] )?(?:never|do not) use ").replace_all(src, "${1}Deny ");
    for (i, raw, shell) in contents(&lines, false, true) {
        if shell || raw.len() > 512 {
            continue;
        }
        if matches!(name(p), "CLAUDE.md" | "AGENTS.md" | "GEMINI.md") {
            let line = code().replace_all(raw, "");
            for m in re!(r"(?:^|\s)@((?:\.\.?/)?[\w./-]+\.(?:md|mdc|txt))").captures_iter(&line) {
                let rest = &line[m.get(0).unwrap().end()..];
                if !rest.starts_with(char::is_whitespace) && !matches!(rest, "" | "." | "," | ";") {
                    continue;
                }
                if let Some(target) = local(folder, &m[1])
                    && state(repo, &target) == Some(false)
                {
                    let rule = "agent-include-missing";
                    a.count(rule);
                    let mut refs = vec![site(p, i, "instruction include")];
                    prior(repo, &target, &mut refs);
                    review(
                        a,
                        rule,
                        path_str(&target),
                        format!(
                            "Cannot resolve @{} from {}. Verify the include base and client support.",
                            &m[1],
                            p.display()
                        ),
                        refs,
                        None,
                    );
                }
            }
        }
        let directive = re!(
            r"(?i)^(?:[-*] )?(?:(allow|deny|disallow|forbid|never use|do not use|always use) (?:the )?(?:tool )?|((?:dis)?allowed[- ]tools|denied tools): *)\[?([\w.,` -]+?)\]?(?: tool)?[.!]?$"
        );
        let Some(m) = directive.captures(raw.trim()) else {
            continue;
        };
        let verb = m
            .get(1)
            .or_else(|| m.get(2))
            .unwrap()
            .as_str()
            .to_lowercase();
        let allow = matches!(
            verb.as_str(),
            "allow" | "always use" | "allowed-tools" | "allowed tools"
        );
        for tool in m[3].split(',') {
            let key = tool.trim().trim_matches(char::from(96)).to_lowercase();
            if matches!(
                key.as_str(),
                "bash"
                    | "read"
                    | "write"
                    | "edit"
                    | "multiedit"
                    | "glob"
                    | "grep"
                    | "webfetch"
                    | "websearch"
                    | "notebookedit"
                    | "task"
                    | "agent"
                    | "shell"
                    | "execute"
                    | "terminal"
            ) {
                let role = if allow { "allowed tool" } else { "denied tool" };
                access.entry((folder, key)).or_default()[usize::from(!allow)]
                    .push(site(p, i, role));
            }
        }
    }
}
#[derive(Clone)]
struct Directive<'a> {
    path: &'a Path,
    row: usize,
    cmd: String,
    ci: bool,
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let mut policies = BTreeMap::<_, BTreeMap<_, BTreeMap<_, _>>>::new();
    let mut prohibited = BTreeMap::<_, Vec<_>>::new();
    let mut ci = BTreeMap::<_, BTreeMap<_, _>>::new();
    let mut access = Permissions::new();
    for (path, source) in repo.files.iter().chain(&repo.auxiliary) {
        let p = path.as_path();
        if parent(p) == Path::new(".github/workflows") {
            for (row, cmd) in workflow(source) {
                for (purpose, value) in facts(cmd) {
                    ci.entry(purpose.to_owned())
                        .or_default()
                        .entry(value)
                        .or_insert((p, row, cmd));
                }
            }
            continue;
        }
        let editor =
            [Path::new(".cursor/rules"), Path::new(".windsurf/rules")].contains(&parent(p));
        let folder = if editor {
            Path::new("")
        } else if matches!(name(p), "AGENTS.md" | "CLAUDE.md" | "GEMINI.md")
            || p == Path::new(".github/copilot-instructions.md")
        {
            base(p)
        } else {
            continue;
        };
        let mut scoped = false;
        if editor {
            let Some(header) = re!(r"(?s)^---\s*\n(.*?)\n---\s*(?:\n|$)").captures(source) else {
                continue;
            };
            if !re!(r"(?im)^(alwaysApply: *true|trigger: *always_on)\s*$").is_match(&header[1]) {
                check_scope(repo, a, p, &header[1]);
                continue;
            }
            scoped = re!(r"(?m)^globs?\s*:").is_match(&header[1]);
        }
        guidance(repo, a, p, source, folder, &mut access);
        if scoped {
            continue;
        }
        let normalized = re!(r"(?im)^([-*] )?(?:never|do not|don't) ((?:use|run|execute) )")
            .replace_all(source, "$1$2");
        let lines: Vec<_> = source.lines().collect();
        for (row, raw, shell) in contents(&normalized, false, false) {
            if shell||raw.len()>300||re!(r"(?i)\b(if|when|unless|instead|except|may|can|optional|example|local|alternatively|or)\b").is_match(raw){continue}
            let Some(m)=re!(r"(?i)^(?:[-*] )?(?:(?:in |for )?ci[: ,]+)?(?:(?:always|must|only) )?(?:(?:use|run|execute|install with|test with|build with) |(?:package manager|test command|build command|lint command|tests?|build|lint):\s*)(?:only )?`?([\w .:/-]+?)`?(?: (?:only|in ci|for (?:tests?|testing|builds?|everything)))?[.!]?$").captures(raw.trim())else{continue};
            let cmd = &m[1];
            for (purpose, value) in facts(cmd) {
                let d = Directive {
                    path: p,
                    row,
                    cmd: cmd.to_owned(),
                    ci: re!(r"(?i)\bci\b").is_match(raw),
                };
                if raw != lines[row - 1] {
                    if purpose != "manager" || value == cmd {
                        prohibited
                            .entry((folder, purpose.to_owned(), value))
                            .or_default()
                            .push(d);
                    }
                } else {
                    policies
                        .entry((folder, purpose.to_owned()))
                        .or_default()
                        .entry((editor, p))
                        .or_default()
                        .insert(value, d);
                }
            }
        }
    }
    for ((folder, tool), [mut allow, deny]) in access {
        if allow.is_empty() || deny.is_empty() {
            continue;
        }
        let rule = "agent-tool-conflict";
        a.count(rule);
        allow.extend(deny);
        review(
            a,
            rule,
            &tool,
            format!("Instructions both permit and prohibit {tool}. Check client and scope."),
            allow,
            scope(folder),
        );
    }
    for ((folder, purpose), files) in policies {
        let items: Vec<_> = files
            .into_values()
            .filter(|v| v.len() == 1)
            .flatten()
            .collect();
        let conflict = "agent-instruction-conflict";
        for (value, d) in &items {
            let path = d.path.display();
            let cmd = &d.cmd;
            if purpose == "manager" {
                let mut locks = repo.lockfiles.iter().filter(|(p, _)| parent(p) == folder);
                if let Some((lock, manager)) = locks.next()
                    && locks.next().is_none()
                    && value != manager
                {
                    let rule = "agent-lockfile";
                    a.count(rule);
                    review(
                        a,
                        rule,
                        &format!("{value}/{manager}"),
                        format!(
                            "{path} specifies {cmd}. {} belongs to {manager}. Confirm which manager owns this workspace.",
                            lock.display()
                        ),
                        vec![
                            site(d.path, d.row, "agent instruction"),
                            site(lock, 1, "lockfile"),
                        ],
                        None,
                    );
                }
            }
            for other in prohibited
                .get(&(folder, purpose.clone(), value.clone()))
                .into_iter()
                .flatten()
                .filter(|o| o.path != d.path)
            {
                a.count(conflict);
                review(
                    a,
                    conflict,
                    &format!("{purpose}/{value}"),
                    format!(
                        "{path} specifies {cmd}. {} prohibits {}. Check the scope of each instruction.",
                        other.path.display(),
                        other.cmd
                    ),
                    vec![
                        site(d.path, d.row, "agent instruction"),
                        site(other.path, other.row, "prohibition"),
                    ],
                    scope(folder),
                );
            }
        }
        if items.len() > 1 {
            a.count(conflict);
            let refs = items
                .iter()
                .map(|(_, d)| site(d.path, d.row, "agent instruction"))
                .collect();
            if items.iter().any(|(v, _)| v != &items[0].0) {
                let detail = items
                    .iter()
                    .map(|(_, d)| format!("{} specifies {}", d.path.display(), d.cmd))
                    .collect::<Vec<_>>()
                    .join(", ");
                review(
                    a,
                    conflict,
                    &purpose,
                    format!(
                        "Different {purpose} instructions in {}. {detail}. Confirm whether the tools intentionally use different workflows.",
                        path_str(folder)
                    ),
                    refs,
                    scope(folder),
                );
            } else {
                link(a, conflict, &purpose, refs);
            }
        }
        if folder != Path::new("") {
            continue;
        }
        let Some(values) = ci.get(&purpose).filter(|v| v.len() == 1) else {
            continue;
        };
        let (actual, &(source, number, command)) = values.first_key_value().unwrap();
        for (value, d) in items {
            if purpose != "manager" && !d.ci {
                continue;
            }
            let rule = "agent-ci-command";
            a.count(rule);
            let refs = vec![
                site(d.path, d.row, "agent instruction"),
                site(source, number, "workflow run"),
            ];
            if actual == &value {
                link(a, rule, &purpose, refs);
                continue;
            }
            let cmd = d.cmd;
            let replacement = if purpose == "manager" {
                actual
            } else {
                command
            };
            a.finding(rule,&purpose,format!("The instruction specifies {cmd}. GitHub Actions runs {command}. Check which command is intended for CI."),refs,"review",None,(purpose!="manager"||cmd==value).then_some((&cmd,replacement)));
        }
    }
}
#[test]
fn conditional_workflows_skip() {
    assert!(workflow("steps:\n  - run: npm install\n    if: always()").is_empty());
    assert_eq!(facts("npm run test")[1].1, "npm test");
}
