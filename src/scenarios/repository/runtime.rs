//! Compare literal version requirements and pins only when their package scope and ranges are clear.
use super::*;
type Version = [u32; 3];
fn interval(value: &str, origin: &str) -> Option<(Version, Version)> {
    let (mut low, mut high) = ([0; 3], [100000, 0, 0]);
    let selector =
        !matches!(origin, "package.json" | "pyproject.toml" | "go.mod") && !origin.ends_with(".md");
    let py = origin == "pyproject.toml";
    let value = value.trim();
    let terms: Vec<_> = if py {
        value.split(',').map(str::trim_start).collect()
    } else if let Some((l, r)) = value
        .split_once('<')
        .filter(|(s, _)| s.ends_with(char::is_whitespace))
    {
        vec![l.trim_end(), &value[value.len() - r.len() - 1..]]
    } else {
        vec![value]
    };
    if terms.len() > 1
        && !(terms.len() == 2 && terms[0].starts_with(">=") && terms[1].starts_with('<'))
    {
        return None;
    }
    for term in terms {
        let m=re!(r"^(>=|<|==|=)?[ \t]*v?((?:0|[1-9][0-9]{0,4})(?:\.(?:0|[1-9][0-9]{0,4})){0,2})(\.[xX*])?$").captures(term)?;
        let op = m.get(1).map_or("", |x| x.as_str());
        if (!op.is_empty() && (selector || m.get(3).is_some()))
            || (py && (!matches!(op, ">=" | "<" | "==") || term.contains('v')))
            || (origin == "package.json" && op == "==")
        {
            return None;
        }
        let mut exact = [0; 3];
        let mut last = 0;
        for (i, num) in m[2].split('.').enumerate() {
            last = i;
            exact[i] = num.parse().ok()?;
        }
        if last == 2 && m.get(3).is_some() {
            return None;
        }
        if op == "<" {
            high = high.min(exact);
        } else {
            low = low.max(exact);
            if op != ">=" {
                exact[if py { 2 } else { last }] += 1;
                high = high.min(exact);
            }
        }
    }
    (low < high).then_some((low, high))
}
fn manifest(repo: &Repo, p: &Path, s: &str) -> Option<(usize, String)> {
    let (pattern, val) = match name(p) {
        "package.json" => (
            re!(r#""node"\s*:"#),
            repo.packages.get(p)?["engines"]["node"]
                .as_str()?
                .to_owned(),
        ),
        "pyproject.toml" => (
            re!(r"(?m)^[ \t]*requires-python\s*="),
            s.parse::<toml::Table>()
                .ok()?
                .get("project")?
                .get("requires-python")?
                .as_str()?
                .to_owned(),
        ),
        _ => (
            re!(r"(?m)^go[ \t]+"),
            format!(
                ">={}",
                &re!(r"(?m)^go[ \t]+([0-9.]+)[ \t]*(?://.*)?$").captures(s)?[1]
            ),
        ),
    };
    let mut matches = pattern.find_iter(s);
    let m = matches.next()?;
    (val.len() <= 80 && matches.next().is_none())
        .then(|| (s[..m.start()].matches('\n').count() + 1, val))
}
fn workflow(s: &str) -> Vec<(usize, &str, &str)> {
    let mut out = vec![];
    let mut action = None;
    let mut block = None;
    for (i, line) in numbered(s) {
        let line = line.split('#').next().unwrap().trim_end();
        let depth = line.len() - line.trim_start().len();
        if line.is_empty() || block.is_some_and(|v| depth > v) {
            continue;
        }
        block = re!(r":\s*[|>][+-]?$").is_match(line).then_some(depth);
        if line.trim_start().starts_with('-') || action.is_some_and(|(_, d, _)| depth < d) {
            action = None;
        }
        if let Some(m) =
            re!(r"^(\s*(?:-\s+)?)uses:\s*actions/setup-(node|python|go)@[\w./-]+$").captures(line)
        {
            action = Some((m.get(2).unwrap().as_str(), m[1].len(), false));
        } else if let Some((runtime, level, active)) = action {
            if depth == level {
                action = Some((runtime, level, line.trim() == "with:"));
            } else if active
                && let Some(raw) = line.trim().strip_prefix(&format!("{runtime}-version:"))
            {
                let raw = raw.trim();
                let version =
                    if raw.starts_with(['\'', '"']) && raw.len() > 1 && raw.ends_with(&raw[..1]) {
                        &raw[1..raw.len() - 1]
                    } else {
                        raw
                    };
                if re!(r"^v?[0-9.]+(?:\.x)?$").is_match(version) {
                    out.push((i, runtime, version));
                }
            }
        }
    }
    out
}
#[derive(Default)]
struct Group<'a> {
    claims: Vec<(&'a Path, usize, String)>,
    pins: Vec<(&'a Path, usize, String)>,
}
fn unique<'a>(items: &'a [(&Path, usize, String)]) -> Vec<(&'a Path, usize, &'a str)> {
    let mut seen = BTreeMap::new();
    for &(p, i, ref v) in items {
        let prev = seen.entry(p).or_insert(Some((p, i, v.as_str())));
        if prev.is_some_and(|(_, _, value)| value != v) {
            *prev = None;
        }
    }
    seen.into_values().flatten().collect()
}
pub(super) fn check(repo: &Repo, a: &mut Audit) {
    let mut groups = BTreeMap::<_, Group>::new();
    let mut packages = BTreeMap::<_, BTreeSet<_>>::new();
    let workflow_dir = Path::new(".github/workflows");
    for (path, data) in &repo.auxiliary {
        let dir = parent(path);
        match name(path) {
            "package.json" | "pyproject.toml" | "go.mod" => {
                let runtime = match name(path) {
                    "package.json" => "node",
                    "go.mod" => "go",
                    _ => "python",
                };
                packages.entry(runtime).or_default().insert(dir);
                if let Some((i, value)) = manifest(repo, path, data) {
                    groups
                        .entry((dir, runtime.to_owned()))
                        .or_default()
                        .claims
                        .push((path, i, value));
                }
            }
            ".python-version" | ".nvmrc" | ".node-version" if data.trim().len() <= 30 => {
                let runtime = if name(path) == ".python-version" {
                    "python"
                } else {
                    "node"
                };
                let i = data[..data.len() - data.trim_start().len()]
                    .matches('\n')
                    .count()
                    + 1;
                groups
                    .entry((dir, runtime.to_owned()))
                    .or_default()
                    .pins
                    .push((path, i, data.trim().to_owned()));
            }
            "Dockerfile" if !data.contains("<<") => {
                for (i, s) in numbered(data) {
                    if let Some(m)=re!(r"(?i)^\s*FROM\s+(?:--platform=\S+\s+)?(?:docker.io/(?:library/)?)?(node|python|golang):([0-9.]+)(?:-(?:alpine|slim|bookworm|bullseye|trixie|buster|stretch|jammy)[\w.-]*)?(?:@sha256:[0-9a-f]{64})?(?:\s+AS\s+[\w.-]+)?\s*$").captures(s){
 groups.entry((dir,m[1].to_lowercase().replace("golang","go"))).or_default().pins.push((path,i,m[2].to_owned()));
 }
                }
            }
            _ if dir == workflow_dir => {
                for (i, runtime, value) in workflow(data) {
                    groups
                        .entry((Path::new(""), runtime.to_owned()))
                        .or_default()
                        .pins
                        .push((path, i, value.to_owned()));
                }
            }
            _ => (),
        }
    }
    for (p, data) in docs(repo).filter(|(p, _)| instruction(p) || name(p) == "README.md") {
        for (i, s) in prose(data) {
            if s.len() > 240 || historical(s) {
                continue;
            }
            if let Some(m)=re!(r"(?i)^\s*(?:[-*]\s+)?(?:requires?\s+|prerequisites?:\s*|minimum\s+)(node(?:\.js)?|python|go)\s*:?\s*(>=|==|=)?\s*v?([0-9]+(?:\.[0-9]+){0,2})(\+| or (?:newer|later|higher))?\.?\s*$").captures(&s.replace('`',"").replace("**","")){
 let op=m.get(2).map_or(">=",|v|v.as_str());if op.starts_with('=')&&m.get(4).is_some(){continue}
 groups.entry((parent(p),m[1].to_lowercase().replace(".js",""))).or_default().claims.push((p,i,format!("{op}{}",&m[3])));
 }
        }
    }
    for ((dir, runtime), g) in groups {
        let claims = unique(&g.claims);
        for &(doc, row, value) in &claims {
            let Some((low, high)) = interval(value, name(doc)) else {
                continue;
            };
            let mut pins = unique(&g.pins);
            if ext(doc) == "md" {
                pins.extend(claims.iter().filter(|(p, ..)| ext(p) != "md").copied());
            }
            for (path, line, pin) in pins {
                if parent(path) == workflow_dir
                    && packages
                        .get(runtime.as_str())
                        .is_some_and(|s| s.iter().any(|p| *p != dir))
                {
                    continue;
                }
                let Some((start, end)) = interval(pin, name(path)) else {
                    continue;
                };
                let subject = format!("{runtime}/{}/{}", doc.display(), path.display());
                let rule = "runtime-requirement";
                let refs = vec![
                    site(doc, row, "runtime requirement"),
                    site(path, line, "declared version"),
                ];
                if high <= start || end <= low {
                    a.count(rule);
                    review(
                        a,
                        rule,
                        &subject,
                        format!(
                            "{runtime} {value} and {pin} have no common version. Check whether both declarations apply to the same build."
                        ),
                        refs,
                        None,
                    );
                } else if low <= start && end <= high {
                    a.count(rule);
                    link(a, rule, &subject, refs);
                }
            }
        }
    }
}
#[test]
fn bounded_ranges() {
    assert_eq!(
        interval(">=20 <23", "package.json"),
        Some(([20, 0, 0], [23, 0, 0]))
    );
    assert_eq!(
        interval("3.11", "Dockerfile"),
        Some(([3, 11, 0], [3, 12, 0]))
    );
    assert_eq!(interval(">=3.11", "Dockerfile"), None);
}
