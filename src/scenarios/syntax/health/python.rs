//! Resolve unique local imports, constructors and re-exports without importing Python.
//! Follow at most three helper calls and 64 bodies per test. Retain the chain and
//! assertion site separately from direct test evidence.
use super::*;
use crate::scenarios::python::{bound_names, imported, imports, syntax::N as Py};

type Aliases = BTreeMap<String, (PathBuf, Option<String>, usize)>;
type Key = (PathBuf, String);
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Origin {
    Call(usize),
    Param(String),
}
#[derive(Default)]
pub(super) struct Routine {
    name: String,
    line: usize,
    params: Vec<String>,
    pub calls: Vec<Call>,
    checks: BTreeMap<String, usize>,
    pub assertion: Option<usize>,
    pub skipped: bool,
    disabled: bool,
}
#[derive(Default)]
pub(super) struct Python {
    aliases: HashMap<PathBuf, Aliases>,
    declarations: HashMap<PathBuf, BTreeSet<String>>,
    helpers: HashMap<Key, Routine>,
    pub tests: HashMap<(PathBuf, usize), Routine>,
}
fn qualified(mut n: Py) -> String {
    let mut parts = vec![];
    let mut instance = false;
    while n.is("attribute") {
        parts.push(n.field("attribute").text());
        n = n.field("object");
        if n.is("call") && !instance {
            instance = true;
            n = n.func();
        }
    }
    if !n.is("identifier") {
        return String::new();
    }
    parts.push(n.id());
    parts.reverse();
    parts.join(".")
}
fn inputs<'a>(n: Py<'a>, methods: &BTreeMap<String, usize>) -> Option<Vec<Py<'a>>> {
    if n.is("assert_statement") {
        return Some(vec![n.at(0)]);
    }
    if !n.is("call") {
        return None;
    }
    let target = qualified(n.func());
    if target
        .strip_prefix("self.")
        .is_some_and(|s| methods.contains_key(s))
    {
        return None;
    }
    if matches!(
        target.as_str(),
        "pytest.raises"
            | "self.assertRaises"
            | "self.assertRaisesRegex"
            | "self.fail"
            | "pytest.fail"
    ) {
        return Some(vec![]);
    }
    if target
        .strip_prefix("self.assert")
        .is_some_and(|s| s.starts_with(char::is_uppercase))
    {
        let len = if matches!(
            target.as_str(),
            "self.assertTrue" | "self.assertFalse" | "self.assertIsNone" | "self.assertIsNotNone"
        ) {
            1
        } else {
            2
        };
        return Some(n.args().into_iter().take(len).collect());
    }
    None
}
struct Context<'a> {
    repo: &'a Repo,
    path: &'a Path,
    source: &'a str,
    aliases: &'a Aliases,
    globals: &'a BTreeSet<String>,
    owner: &'a str,
    methods: &'a BTreeMap<String, usize>,
    skipped: bool,
}
fn routine(ctx: &Context, f: Py, mut nested: Option<&mut HashMap<Key, Routine>>) -> Routine {
    let path = ctx.path;
    let mut out = Routine {
        name: if ctx.owner.is_empty() {
            f.name().into()
        } else {
            format!("{}.{}", ctx.owner, f.name())
        },
        line: f.line(),
        skipped: ctx.skipped,
        disabled: ctx.skipped || f.decorated(),
        ..Default::default()
    };
    let nodes = f.body().scope().collect::<Vec<_>>();
    let names = bound_names(f.node.unwrap(), ctx.source);
    let local = imports(ctx.repo, path, ctx.source, f.node.unwrap());
    let params = f.params();
    out.params = params
        .iter()
        .filter(|p| !p.kw_only)
        .map(|p| p.name.to_owned())
        .collect();
    let receiver = if !ctx.owner.is_empty()
        && out
            .params
            .first()
            .is_some_and(|k| matches!(k.as_str(), "self" | "cls"))
    {
        Some(out.params.remove(0))
    } else {
        None
    };
    let mut assignments = HashMap::new();
    let mut inner = HashMap::new();
    for stmt in f.body().children() {
        if let Some(helpers) = nested.as_mut()
            && stmt.sync()
            && names.get(stmt.name()) == Some(&1)
        {
            let symbol = format!("{}.{}@{}.{}", ctx.owner, f.name(), f.line(), stmt.name());
            let outer = ctx
                .aliases
                .iter()
                .filter(|(k, _)| !names.contains_key(k.split('.').next().unwrap()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let globals = ctx
                .globals
                .iter()
                .filter(|k| !names.contains_key(*k))
                .cloned()
                .collect();
            let child = Context {
                aliases: &outer,
                globals: &globals,
                owner: "",
                methods: &BTreeMap::new(),
                ..*ctx
            };
            let mut helper = routine(&child, stmt, None);
            helper.name = symbol.clone();
            inner.insert(stmt.name(), (helper.line, symbol.clone()));
            helpers.insert((path.into(), symbol), helper);
        }
        if stmt.is("assignment")
            && stmt.field("left").is("identifier")
            && names.get(stmt.field("left").id()) == Some(&1)
            && stmt.field("right").is("call")
        {
            assignments.insert(stmt.field("left").id(), stmt.field("right"));
        }
    }
    let resolve = |mut target: String, line: usize| -> Option<Key> {
        if target.is_empty() {
            return None;
        }
        if let Some((at, name)) = inner.get(target.as_str())
            && *at < line
        {
            return Some((path.into(), name.clone()));
        }
        if let Some((root, tail)) = target.split_once('.') {
            if Some(root) == receiver.as_deref() && names.get(root) == Some(&1) {
                return Some((path.into(), format!("{}.{tail}", ctx.owner)));
            }
            if let Some(v) = assignments.get(root).filter(|v| v.line() < line) {
                let base = qualified(v.func());
                if base.is_empty() {
                    return None;
                }
                target = format!("{base}.{tail}");
            }
        }
        let root = target.split('.').next()?;
        if names.contains_key(root) {
            let mut key = target.as_str();
            loop {
                if let Some(v) = local.get(key).filter(|v| v.2 < line) {
                    return imported(&BTreeMap::from([(key.to_owned(), v.clone())]), &target);
                }
                key = key.rsplit_once('.')?.0;
            }
        }
        imported(ctx.aliases, &target).or_else(|| {
            ctx.globals
                .contains(root)
                .then(|| (path.into(), target.clone()))
        })
    };
    let origin = |v: Py| -> Option<Origin> {
        if v.is("identifier") {
            if let Some(call) = assignments.get(v.id()).filter(|c| c.line() < v.line()) {
                return Some(Origin::Call(call.node?.id()));
            }
            if names.get(v.id()) == Some(&1)
                && params
                    .iter()
                    .any(|p| p.name == v.id() && Some(p.name) != receiver.as_deref())
            {
                return Some(Origin::Param(v.id().into()));
            }
        }
        if v.is("call") {
            return Some(Origin::Call(v.node?.id()));
        }
        None
    };
    let receivers = nodes
        .iter()
        .filter(|n| n.is("call"))
        .filter_map(|n| n.receiver().node.map(|v| v.id()))
        .collect::<HashSet<_>>();
    let mut checked = HashMap::new();
    let mut negative = HashSet::new();
    let mut returned = HashSet::new();
    for &n in &nodes {
        if let Some(values) = inputs(n, ctx.methods) {
            out.assertion.get_or_insert(n.line());
            for child in values.into_iter().flat_map(Py::scope) {
                if child.node.is_some_and(|v| receivers.contains(&v.id())) {
                    continue;
                }
                if let Some(value) = origin(child) {
                    checked.insert(value, n.line());
                }
            }
        }
        if n.is("with_statement")
            && n.at(0).scope().any(|it| {
                it.is("call")
                    && matches!(
                        qualified(it.func()).as_str(),
                        "pytest.raises" | "self.assertRaises" | "self.assertRaisesRegex"
                    )
            })
        {
            for value in n.body().scope().filter(|c| c.is("call")).filter_map(origin) {
                checked.insert(value.clone(), n.line());
                negative.insert(value);
            }
        }
        if n.is("return_statement")
            && let Some(v) = origin(n.at(0))
        {
            returned.insert(v);
        }
    }
    let mut positions = HashMap::new();
    for n in nodes.into_iter().filter(|n| n.is("call")) {
        let Some(target) = resolve(qualified(n.func()), n.line()) else {
            continue;
        };
        let args = n.args();
        let mut arguments = vec![];
        if !args.iter().any(|v| v.is("list_splat")) {
            for (i, arg) in args.iter().enumerate() {
                if let Some(v) = origin(*arg) {
                    arguments.push((i.to_string(), v));
                }
            }
        }
        for arg in n.keywords() {
            if !arg.name().is_empty()
                && let Some(v) = origin(arg.field("value"))
            {
                arguments.push((arg.name().into(), v));
            }
        }
        let value = args
            .first()
            .filter(|n| n.is("integer") || n.is("unary_operator") && n.text().starts_with('-'))
            .and_then(|n| n.text().replace('_', "").parse::<i64>().ok())
            .map(|v| v.to_string())
            .unwrap_or_default();
        let id = n.node.unwrap().id();
        let key = Origin::Call(id);
        positions.insert(id, out.calls.len());
        out.calls.push(Call {
            target,
            line: n.line(),
            assertion: checked.get(&key).copied(),
            negative: negative.contains(&key),
            value,
            arguments,
            returned: returned.contains(&key),
        });
    }
    for call in &mut out.calls {
        call.arguments.retain_mut(|(_, origin)| match origin {
            Origin::Param(_) => true,
            Origin::Call(i) => {
                if let Some(&index) = positions.get(i) {
                    *i = index;
                    true
                } else {
                    false
                }
            }
        });
    }
    for (key, line) in checked {
        if let Origin::Param(p) = key {
            out.checks.insert(p, line);
        }
    }
    out
}

impl Python {
    pub(super) fn add(&mut self, repo: &Repo, path: &Path, root: N) {
        let tree = Py::new(root.0, root.1);
        let names = bound_names(root.0, root.1);
        let globals = tree
            .children()
            .map(Py::definition)
            .filter(|n| {
                matches!(n.kind(), "class_definition" | "function_definition")
                    && names.get(n.name()) == Some(&1)
                    && !names.contains_key("*")
            })
            .map(|n| n.name().to_string())
            .collect::<BTreeSet<_>>();
        let aliases = imports(repo, path, root.1, root.0);
        if test_path(path)
            || matches!(
                path.file_stem().and_then(|s| s.to_str()),
                Some("helpers" | "testutils" | "test_helpers")
            )
        {
            let collect = |this: &mut Self,
                           body: Py,
                           owner: &str,
                           methods: &BTreeMap<String, usize>,
                           skipped: bool| {
                let ctx = Context {
                    repo,
                    path,
                    source: root.1,
                    aliases: &aliases,
                    globals: &globals,
                    owner,
                    methods,
                    skipped,
                };
                for f in body
                    .children()
                    .map(Py::definition)
                    .filter(|n| n.is("function_definition"))
                {
                    let summary = routine(&ctx, f, Some(&mut this.helpers));
                    if f.name().starts_with("test") && test_path(path) {
                        this.tests.insert((path.into(), f.line()), summary);
                    } else if owner.is_empty() && globals.contains(f.name())
                        || !owner.is_empty() && methods.get(f.name()) == Some(&1)
                    {
                        this.helpers
                            .insert((path.into(), summary.name.clone()), summary);
                    }
                }
            };
            collect(self, tree, "", &BTreeMap::new(), false);
            for cls in tree
                .children()
                .map(Py::definition)
                .filter(|n| n.is("class_definition") && globals.contains(n.name()))
            {
                let skipped = cls.decorators().any(|d| {
                    matches!(
                        qualified(if d.is("call") { d.func() } else { d })
                            .rsplit('.')
                            .next(),
                        Some("skip" | "skipIf" | "skipUnless" | "skipif")
                    )
                });
                collect(
                    self,
                    cls.body(),
                    cls.name(),
                    &bound_names(cls.node.unwrap(), root.1),
                    skipped,
                );
            }
        }
        self.aliases.insert(path.into(), aliases);
        self.declarations.insert(path.into(), globals);
    }
    pub(super) fn resolve(&self, path: &Path, name: &str) -> Option<Key> {
        let mut target =
            imported(self.aliases.get(path)?, name).unwrap_or_else(|| (path.into(), name.into()));
        let mut seen = HashSet::new();
        while !self
            .declarations
            .get(&target.0)?
            .contains(target.1.split('.').next()?)
        {
            if seen.len() >= 4 || !seen.insert(target.0.clone()) {
                return None;
            }
            target = imported(self.aliases.get(&target.0)?, &target.1)?;
        }
        Some(target)
    }
    pub(super) fn traces<'a>(
        &'a self,
        path: &'a Path,
        root: &'a Routine,
    ) -> (Vec<Value>, Vec<(&'a Call, Value, bool)>) {
        let mut pending = vec![(
            path,
            root,
            Vec::<Value>::new(),
            HashMap::<String, (&Path, &Call)>::new(),
            HashSet::new(),
            None::<Value>,
        )];
        let mut delegated = vec![];
        let mut evidence = vec![];
        for _ in 0..64 {
            let Some((source, helper, via, received, mut visited, result_check)) = pending.pop()
            else {
                break;
            };
            if !via.is_empty() {
                if let Some(line) = helper.assertion {
                    delegated.push(
                        json!({"test":loc(path,root.line),"via":via,"assertion":loc(source,line)}),
                    );
                }
                let mut record = |file: &Path, call: &'a Call, check: Option<Value>| {
                    let mut row = json!({"call":loc(file,call.line),"via":via});
                    if let Some(site) = &check {
                        row["assertion"] = site.clone();
                    }
                    evidence.push((call, row, check.is_some()));
                };
                for call in &helper.calls {
                    record(
                        source,
                        call,
                        call.assertion
                            .map(|line| loc(source, line))
                            .or_else(|| result_check.clone().filter(|_| call.returned)),
                    );
                }
                for (name, &line) in &helper.checks {
                    if let Some(&(file, call)) = received.get(name) {
                        record(file, call, Some(loc(source, line)));
                    }
                }
            }
            if via.len() >= 3 {
                continue;
            }
            visited.insert((source.to_owned(), helper.name.clone()));
            for call in &helper.calls {
                let Some(next) = self
                    .helpers
                    .get(&call.target)
                    .filter(|r| !r.disabled && !visited.contains(&call.target))
                else {
                    continue;
                };
                let mut passed = HashMap::new();
                for (k, arg) in &call.arguments {
                    let key = if let Ok(index) = k.parse::<usize>() {
                        let Some(key) = next.params.get(index) else {
                            continue;
                        };
                        key
                    } else {
                        k
                    };
                    match arg {
                        Origin::Call(i) => {
                            passed.insert(key.clone(), (source, &helper.calls[*i]));
                        }
                        Origin::Param(p) => {
                            if let Some(&v) = received.get(p) {
                                passed.insert(key.clone(), v);
                            }
                        }
                    }
                }
                let check = call
                    .assertion
                    .map(|line| loc(source, line))
                    .or_else(|| result_check.clone().filter(|_| call.returned));
                let mut chain = via.clone();
                chain.push(loc(source, call.line));
                pending.push((&call.target.0, next, chain, passed, visited.clone(), check));
                if pending.len() >= 64 {
                    break;
                }
            }
        }
        (delegated, evidence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegated_check_credits_the_assertion_site_only() {
        let audit = fixture(&[
            ("pkg/api.py", "def ready(n): return n > 2"),
            ("pkg/tests/helpers.py", "def verify(actual): assert actual"),
            (
                "pkg/tests/test_api.py",
                "from .helpers import verify\nfrom ..api import ready\ndef test_edge():\n    result = ready(2)\n    verify(result)",
            ),
        ]);
        let row = &audit.health["functions"][0];
        assert_eq!(row["links"], "test_only");
        assert_eq!(row["assertions"], json!([]));
        assert_eq!(row["boundaries"][0]["tested"], false);
        assert_eq!(
            row["indirect_assertions"][0],
            json!({
                "call": {"path":"pkg/tests/test_api.py","line":4},
                "via": [{"path":"pkg/tests/test_api.py","line":5}],
                "assertion": {"path":"pkg/tests/helpers.py","line":1}
            })
        );
    }

    #[test]
    fn lexical_shadowing_and_nested_tests() {
        let audit = fixture(&[
            ("api.py", "def value(): return 1"),
            (
                "test_api.py",
                "import api\ndef test_shadow(api): assert api.value()\ndef test_nested():\n    def capture(): return api.value()\n    assert capture() == 1",
            ),
        ]);
        let row = &audit.health["functions"][0];
        assert_eq!(row["tests"], json!([]));
        assert_eq!(row["indirect_assertions"][0]["assertion"]["line"], 5);
    }
}
