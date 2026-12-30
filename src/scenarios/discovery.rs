//! Read only eligible files. Never follow links, run the target or consult its Git configuration.
use super::*;
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use std::fs;
const MAX_BYTES: u64 = 4 * 1024 * 1024;

pub fn language(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()? {
        "rs" => "rust",
        "java" => "java",
        "go" => "go",
        "py" => "python",
        "ts" => "typescript",
        "js" | "mjs" => "javascript",
        _ => return None,
    })
}
/// Select a bundled grammar by extension. A returned tree may contain recovered
/// syntax errors, so check its root before using it for coverage.
pub fn parse(path: &Path, src: &str) -> Option<Tree> {
    let grammar = match language(path)? {
        "rust" => tree_sitter_rust::LANGUAGE,
        "java" => tree_sitter_java::LANGUAGE,
        "go" => tree_sitter_go::LANGUAGE,
        "python" => tree_sitter_python::LANGUAGE,
        "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        _ => tree_sitter_javascript::LANGUAGE,
    };
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&grammar.into())
        .expect("bundled grammar");
    parser.parse(src, None)
}

struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON with unique object keys")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Unique, M::Error> {
                let mut values = serde_json::Map::new();
                while let Some((k, Unique(v))) = map.next_entry::<String, Unique>()? {
                    if values.insert(k, v).is_some() {
                        return Err(de::Error::custom("ambiguous object keys"));
                    }
                }
                Ok(Unique(Value::Object(values)))
            }
            fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Unique, S::Error> {
                let mut values = Vec::new();
                while let Some(Unique(v)) = seq.next_element()? {
                    values.push(v);
                }
                Ok(Unique(Value::Array(values)))
            }
            fn visit_unit<E>(self) -> Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_bool<E>(self, v: bool) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
        }
        d.deserialize_any(Object)
    }
}
pub fn unique_json(src: &str) -> Option<Value> {
    serde_json::from_str::<Unique>(src).ok().map(|v| v.0)
}
impl Repo {
    pub fn in_scope(&self, path: &Path) -> bool {
        self.tracked.as_ref().is_none_or(|t| t.files.contains(path))
    }

    pub fn directory_in_scope(&self, path: &Path) -> bool {
        self.tracked
            .as_ref()
            .is_none_or(|t| t.directories.contains(path))
    }

    pub fn read(&self, path: &Path, a: &mut Audit) -> Option<String> {
        if !self.in_scope(path) {
            return None;
        }
        let mut file = self.root.clone();
        for part in path.components() {
            if !matches!(
                part,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            ) {
                a.skip("non_regular_or_external");
                return None;
            }
            file.push(part);
            if file.is_symlink() {
                a.skip("non_regular_or_external");
                return None;
            }
        }
        let Ok(meta) = file.metadata() else {
            a.skip("non_regular_or_external");
            return None;
        };
        if !meta.is_file() {
            a.skip("non_regular_or_external");
            return None;
        }
        if meta.len() > MAX_BYTES {
            a.skip("oversize");
            return None;
        }
        match fs::read_to_string(file) {
            Ok(data) => Some(
                data.strip_prefix('\u{feff}')
                    .unwrap_or(&data)
                    .replace("\r\n", "\n")
                    .replace('\r', "\n"),
            ),
            Err(e) => {
                a.errors.push(json!({"path":path,"error":if e.kind()==std::io::ErrorKind::InvalidData{"UnicodeDecodeError"}else{"OSError"}}));
                None
            }
        }
    }
    pub fn tree(&self, path: &Path) -> Option<Node<'_>> {
        self.trees.get(path).map(Tree::root_node)
    }
    /// Index eligible files without following symlinks. Collect read and syntax errors
    /// in the audit so a partial scan cannot silently pass a CI check.
    pub fn discover(root: &Path, health: bool, a: &mut Audit) -> Self {
        Self::discover_scoped(root, health, a, None)
    }

    pub fn discover_scoped(
        root: &Path,
        health: bool,
        a: &mut Audit,
        tracked: Option<Tracked>,
    ) -> Self {
        let mut r = Self {
            tracked,
            root: root.into(),
            health,
            files: BTreeMap::new(),
            auxiliary: BTreeMap::new(),
            packages: BTreeMap::new(),
            scope_files: BTreeSet::new(),
            lockfiles: BTreeMap::new(),
            trees: BTreeMap::new(),
            scope: Value::Null,
            old: None,
        };
        let mut dirs = vec![PathBuf::new()];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = fs::read_dir(root.join(&dir)) else {
                a.errors.push(json!({"path":dir,"error":"OSError"}));
                continue;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    a.errors.push(json!({"path":dir,"error":"OSError"}));
                    continue;
                };
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let path = dir.join(&name);
                let hidden = path.starts_with(".github")
                    || path.starts_with(".cursor")
                    || path.starts_with(".windsurf");
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    if !r.directory_in_scope(&path) {
                        continue;
                    }
                    let virtualenv = || {
                        r.in_scope(&path.join("pyvenv.cfg"))
                            && entry.path().join("pyvenv.cfg").is_file()
                    };
                    if [
                        ".github",
                        ".github/workflows",
                        ".cursor",
                        ".cursor/rules",
                        ".windsurf",
                        ".windsurf/rules",
                    ]
                    .iter()
                    .any(|p| path == Path::new(p))
                        || (!hidden
                            && !name.starts_with('.')
                            && !matches!(
                                name.as_str(),
                                "venv"
                                    | "__pycache__"
                                    | "target"
                                    | "node_modules"
                                    | "vendor"
                                    | "third_party"
                                    | "third-party"
                                    | "dist"
                                    | "build"
                                    | "data"
                            )
                            && !virtualenv())
                    {
                        dirs.push(path);
                    }
                    continue;
                }
                if !r.in_scope(&path) {
                    continue;
                }
                let aux = if hidden {
                    if name.starts_with('.') {
                        continue;
                    }
                    if path == Path::new(".github/copilot-instructions.md") {
                        false
                    } else if (dir == Path::new(".github/workflows")
                        && matches!(
                            path.extension().and_then(|e| e.to_str()),
                            Some("yaml" | "yml")
                        ))
                        || (dir == Path::new(".cursor/rules") && name.ends_with(".mdc"))
                        || (dir == Path::new(".windsurf/rules") && name.ends_with(".md"))
                    {
                        true
                    } else {
                        continue;
                    }
                } else {
                    if !name.starts_with('.') {
                        r.scope_files.insert(path.clone());
                    }
                    let manager = match name.as_str() {
                        "package-lock.json" | "npm-shrinkwrap.json" => "npm",
                        "yarn.lock" => "yarn",
                        "pnpm-lock.yaml" => "pnpm",
                        "bun.lock" | "bun.lockb" => "bun",
                        _ => "",
                    };
                    if !manager.is_empty() && entry.file_type().is_ok_and(|f| f.is_file()) {
                        r.lockfiles.insert(path, manager.into());
                        continue;
                    }
                    let aux = matches!(
                        name.as_str(),
                        "Cargo.toml"
                            | "package.json"
                            | "pyproject.toml"
                            | "go.mod"
                            | "Dockerfile"
                            | ".node-version"
                            | ".nvmrc"
                            | ".python-version"
                            | ".env.example"
                            | ".env.sample"
                            | "Makefile"
                            | "justfile"
                            | "Justfile"
                    );
                    if !aux
                        && (name.starts_with('.')
                            || name.ends_with(".min.js")
                            || name.starts_with('_') && name.ends_with(".go")
                            || language(&path).is_none() && !name.ends_with(".md"))
                    {
                        continue;
                    }
                    aux
                };
                let Some(data) = r.read(&path, a) else {
                    continue;
                };
                if aux {
                    if name == "package.json" {
                        match unique_json(&data) {
                            Some(v) if v.is_object() => {
                                r.packages.insert(path.clone(), v);
                            }
                            None => a.skip("unreadable_package_manifest"),
                            _ => {}
                        }
                    }
                    r.auxiliary.insert(path, data);
                } else {
                    r.files.insert(path, data);
                }
            }
        }
        if !health {
            let go_dirs: BTreeSet<_> = r
                .files
                .iter()
                .filter(|(p, s)| {
                    p.extension().is_some_and(|e| e == "md")
                        && re!(r"(?im)^\|[^\n]*default[^\n]*\|").is_match(s)
                        && re!(r"(?m)^\|\s*`?--?[\w-]+").is_match(s)
                })
                .filter_map(|(p, _)| p.parent().map(Path::to_owned))
                .collect();
            r.files.retain(|p, s| {
                if language(p) != Some("go") || s.contains("@doc ") {
                    return true;
                }
                if p.to_string_lossy().ends_with("_test.go") {
                    return s.contains("\"testing\"")
                        && (s.contains(".Errorf(") || s.contains(".Fatalf("));
                }
                go_dirs.contains(p.parent().unwrap())
                    || s.contains("\"flag\"") && s.contains("flag.")
                    || (s.contains("os.Getenv(") || s.contains("os.LookupEnv("))
                        && p.ancestors().any(|d| {
                            [".env.example", ".env.sample"]
                                .iter()
                                .any(|n| r.auxiliary.contains_key(&d.join(n)))
                        })
            });
        }
        let included: BTreeSet<_> = r
            .files
            .iter()
            .filter(|(p, _)| language(p) == Some("rust"))
            .flat_map(|(p, s)| {
                re!(r#"include!\(\s*"([\w./-]+\.rs)"\s*\)"#)
                    .captures_iter(s)
                    .map(|c| p.parent().unwrap().join(&c[1]))
            })
            .collect();
        for (p, s) in &r.files {
            let Some(mut tree) = parse(p, s) else {
                continue;
            };
            if tree.root_node().has_error()
                && included.contains(p)
                && let Some(candidate) = parse(p, &format!("{s}\n;"))
                && !candidate.root_node().has_error()
            {
                tree = candidate;
                *a.recovered
                    .entry("rust-include-expression".into())
                    .or_default() += 1;
            }
            if language(p) == Some("python")
                && let Some(error) = python::syntax_error(s, tree.root_node())
            {
                a.errors.push(json!({"path":p,"error":error}));
            }
            // The older grammar accepts async and await as ordinary identifiers.
            // Keep the Python 3 syntax error, but recover comment locations when
            // an older identifier is the only issue. Byte offsets must stay intact.
            if tree.root_node().has_error() && language(p) == Some("python") {
                let recovered = re!(r"([.(,]\s*|\b(?:import|from)\s+)(async|await)\b")
                    .replace_all(s, "${1}ident");
                if recovered != *s
                    && let Some(t) = parse(p, &recovered)
                    && !t.root_node().has_error()
                {
                    tree = t;
                }
            }
            if tree.root_node().has_error() {
                let lang = language(p).unwrap();
                a.errors
                    .push(json!({"path":p,"error":format!("{lang} syntax recovery")}));
                if lang != "rust" {
                    continue;
                }
            }
            r.trees.insert(p.clone(), tree);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_keys_in_nested_manifests_are_ambiguous() {
        assert!(unique_json(r#"{"scripts":[{"run":1,"run":2}]}"#).is_none());
        assert!(unique_json(r#"{"scripts":[{"run":1},{"run":2}]}"#).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn auxiliary_reads_stay_under_root_and_skip_symlinked_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        fs::create_dir(&root).unwrap();
        fs::write(tmp.path().join("other"), "outside").unwrap();
        std::os::unix::fs::symlink(tmp.path(), root.join("link")).unwrap();
        let mut audit = Audit::default();
        let repo = Repo::discover(&root, false, &mut audit);
        for name in ["../other", "link/other"] {
            assert_eq!(repo.read(Path::new(name), &mut audit), None);
        }
    }
}
