use serde_json::Value;
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};
use std::{fs, process::Command};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_codeparity-research"))
        .args(args)
        .output()
        .unwrap()
}

#[cfg(unix)]
#[test]
fn accepts_trusted_plugin_and_rejects_bad_reports() {
    let dir = std::env::temp_dir().join(format!("codeparity-protocol-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let plugin = dir.join("external");
    fs::write(
        &plugin,
        r#"#!/bin/sh
cat >/dev/null
echo '{"protocol":1,"coverage":{},"errors":[],"findings":[{}],"claims":[],"complete":true}'
"#,
    )
    .unwrap();
    fs::set_permissions(&plugin, fs::Permissions::from_mode(0o700)).unwrap();
    let args = [
        "scan",
        dir.to_str().unwrap(),
        "--plugin",
        plugin.to_str().unwrap(),
    ];
    let out = run(&args);
    assert!(out.status.success());
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["findings"].as_array().unwrap().len(), 1);
    fs::write(&plugin, "#!/bin/sh\ncat >/dev/null\necho '{}'\n").unwrap();
    assert!(!run(&args).status.success());
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
#[ignore = "requires local MiniLM and ONNX Runtime"]
fn native_retrieval_handles_mixed_repo_and_budget() {
    let dir = std::env::temp_dir().join(format!("codeparity-mixed-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("README.md"),"When the cache is empty, lookup returns null.\n\nA repeated lookup never changes the cache.").unwrap();
    fs::write(
        dir.join("Cache.java"),
        "class Cache { Object lookup(){return null;} }",
    )
    .unwrap();
    fs::write(
        dir.join("check.rs"),
        "fn empty() -> bool { true }\n#[test]\nfn lookup_is_empty() { assert!(empty()); }",
    )
    .unwrap();
    fs::write(
        dir.join("plugin.py"),
        "raise Exception('never execute scanned code')",
    )
    .unwrap();
    symlink("/etc/hosts", dir.join("outside.rs")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_codeparity-research"))
        .current_dir(&dir)
        .env_remove("ORT_DISABLE_TELEMETRY")
        .args(["scan", ".", "--limit", "1"])
        .output()
        .unwrap();
    assert!(!dir.join(":memory:.ses").exists());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["complete"], false);
    assert_eq!(result["coverage"]["deferred"], 1);
    assert_eq!(result["coverage"]["methods"]["test"], 1);
    assert_eq!(result["coverage"]["methods"]["code"], 2);
    assert_eq!(result["coverage"]["files"]["rust"], 1);
    assert_eq!(
        result["claims"][0]["proposals"][0]["condition"]["text"],
        "When the cache is empty"
    );
    assert_eq!(
        result["claims"][0]["proposals"][0]["outcome"]["text"],
        "lookup returns null"
    );
    assert_eq!(result["coverage"]["verified"], 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires local MiniLM and ONNX Runtime"]
fn review_tracks_outer_returns_and_assertions_only() {
    let dir = std::env::temp_dir().join(format!("codeparity-review-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("Cache.java"),
        r#"class Cache {
    /** Returns the stored value when the key exists. */
    String lookup(String key) {
        map.compute(key, (k,v) -> { if (v != null) return v; return ""; });
        if (map.containsKey(key)) {
            return map.get(key);
        } else {
            return null;
        }
    }
}"#,
    )
    .unwrap();
    let scan = |assertion: &str| {
        fs::write(
            dir.join("CacheTest.java"),
            format!(
                r#"class CacheTest {{
            @Test void check() {{
                Cache cache = new Cache();
                Other other = new Other();
                assertThat(other.lookup("key")).isNull();
                {assertion}
            }}
        }}"#
            ),
        )
        .unwrap();
        let out = run(&["scan", dir.to_str().unwrap(), "--extractor", "clauses"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let report = scan(r#"assertThat(cache.lookup("key")).isNotNull();"#);
    assert_eq!(report["coverage"]["review_items"], 1);
    let entry = &report["review"][0];
    assert_eq!(entry["returns"].as_array().unwrap().len(), 2);
    assert_eq!(entry["returns"][0]["line"], 6);
    assert_eq!(entry["returns"][1]["guards"][0]["arm"], "else");
    assert_eq!(
        entry["tests"][0]["observations"][0]["checks"][0]["name"],
        "isNotNull"
    );
    assert_eq!(
        entry["tests"][0]["observations"].as_array().unwrap().len(),
        1
    );
    assert_eq!(report["coverage"]["verified"], 0);
    let reversed = scan(r#"assertThat(cache.lookup("key")).isNull();"#);
    assert_eq!(
        reversed["review"][0]["tests"][0]["observations"][0]["checks"][0]["name"],
        "isNull"
    );
    assert_eq!(reversed["findings"].as_array().unwrap().len(), 0);
    let indirect = scan(
        r#"final String answer = cache.lookup("key"); assertThat(answer.length()).isPositive();"#,
    );
    assert_eq!(
        indirect["review"][0]["tests"][0]["observations"][0]["via"],
        "final_local_member"
    );
    let absent = scan(r#"cache.lookup("key");"#);
    assert_eq!(absent["coverage"]["review_items"], 0);
    assert_eq!(absent["coverage"]["verified"], 0);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn zero_analysis_budget_defers_without_starting_inference() {
    let dir = std::env::temp_dir().join(format!("codeparity-defer-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let scan = dir.join("scan.json");
    fs::write(&scan, r#"{"review":[{},{}]}"#).unwrap();
    let path = scan.to_str().unwrap();
    let output = run(&[
        "analyze", path, "--model", path, "--server", path, "--device", "metal", "--limit", "0",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["deferred"], 2);
    assert_eq!(report["verified"], 0);
    assert_eq!(report["device_requested"], "metal");
    assert_eq!(report["assessments"].as_array().unwrap().len(), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires local MiniLM and ONNX Runtime"]
fn python_scan_preserves_evidence_and_skips_virtualenv() {
    let dir = std::env::temp_dir().join(format!("codeparity-py-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("venv")).unwrap();
    fs::write(dir.join("venv/unrelated.py"), "def invalid(").unwrap();
    fs::write(
        dir.join("settings.py"),
        r#"raise RuntimeError("do not import")
ALLOWED = {"theme"}
def validate(key):
    if key not in ALLOWED:
        raise ValueError(key)
def load(key):
    """If the setting exists, load returns the key."""
    validate(key)
    return key
"#,
    )
    .unwrap();
    fs::write(dir.join("test_settings.py"),"from settings import load\ndef test_setting():\n    value = load('theme')\n    assert value == 'theme'\n").unwrap();
    fs::write(
        dir.join("README.md"),
        "| `--limit` | Only report the first ten items. |\n",
    )
    .unwrap();
    let output = run(&[
        "scan",
        dir.to_str().unwrap(),
        "--language",
        "python",
        "--extractor",
        "clauses",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["complete"], true);
    assert_eq!(report["coverage"]["files"]["python"], 2);
    assert_eq!(report["claims"][0]["kind"], "option_row");
    let trace = &report["review"][0];
    assert_eq!(trace["document"]["lines"][0], 7);
    assert_eq!(
        trace["implementation"]["helpers"]["validate"][0]["lines"][0],
        2
    );
    assert_eq!(trace["tests"][0]["assertion_lines"][0], 4);
    assert_eq!(report["coverage"]["verified"], 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires local MiniLM and ONNX Runtime"]
fn code_first_maps_asserted_messages_and_keeps_support_separate() {
    let dir = std::env::temp_dir().join(format!("codeparity-code-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("examples")).unwrap();
    fs::write(
        dir.join("examples/run.py"),
        "def example():\n    return 1\n",
    )
    .unwrap();
    fs::write(
        dir.join("cli.py"),
        r#"def validate_output(value):
    # Output must be specified
    if not value:
        raise ValueError("please supply output location")
    return value
def load_default():
    return True
"#,
    )
    .unwrap();
    fs::write(
        dir.join("test_cli.py"),
        r#"def test_cli():
    self.assertParseError(["demo"], "please supply output location")
"#,
    )
    .unwrap();
    let output = run(&["scan", dir.to_str().unwrap(), "--code-first"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["coverage"]["support"], 1);
    assert_eq!(report["coverage"]["product_candidates"], 2);
    assert_eq!(report["coverage"]["product_links"]["neither"], 1);
    let rows = report["functions"].as_array().unwrap();
    let target = rows
        .iter()
        .find(|r| r["name"] == "validate_output")
        .unwrap();
    assert_eq!(target["tests"][0]["via"], "asserted_literal");
    assert_eq!(target["context"]["notes"][0]["line"], 2);
    assert!(target["context"]["code"].get("2").is_none());
    assert_eq!(rows[0]["name"], "load_default");
    let filtered = run(&[
        "scan",
        dir.to_str().unwrap(),
        "--code-first",
        "--symbol",
        "load_default",
    ]);
    let selected: Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert_eq!(selected["functions"].as_array().unwrap().len(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires local MiniLM and ONNX Runtime"]
fn rust_assertions_ignore_format_arguments_and_separate_ignored_tests() {
    let dir = std::env::temp_dir().join(format!("codeparity-rust-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("lib.rs"),
        r#"/// Normalizes a value.
fn normalize() -> u8 { 1 }
fn helper() -> u8 { 2 }
#[test] fn regular() { assert_eq!(normalize(), 1, "{}", helper()); }
#[test] #[ignore] fn manual() { assert!(helper() > 1); }
"#,
    )
    .unwrap();
    let output = run(&["scan", dir.to_str().unwrap(), "--code-first"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = json["functions"].as_array().unwrap();
    let first = rows.iter().find(|r| r["name"] == "normalize").unwrap();
    assert_eq!(first["docs"][0]["line"], 1);
    assert_eq!(first["tests"][0]["assertion_lines"][0], 4);
    let second = rows.iter().find(|r| r["name"] == "helper").unwrap();
    assert!(second["tests"].as_array().unwrap().is_empty());
    assert_eq!(second["ignored_test_hints"][0]["name"], "manual");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires local MiniLM and ONNX Runtime"]
fn console_publication_overrides_scripts_folder_for_both_scan_modes() {
    let dir = std::env::temp_dir().join(format!("codeparity-published-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("scripts")).unwrap();
    fs::write(
        dir.join("pyproject.toml"),
        "[project.scripts]\nlookup = 'scripts.entry:main'",
    )
    .unwrap();
    fs::write(
        dir.join("scripts/entry.py"),
        "def main(): return 1\ndef helper(): return 2",
    )
    .unwrap();
    fs::write(dir.join("scripts/internal.py"), "def demo(): return 3").unwrap();
    fs::write(
        dir.join("README.md"),
        "Run lookup to get the current result.",
    )
    .unwrap();
    let folder = dir.to_str().unwrap();
    let output = run(&["scan", folder, "--code-first"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let map: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(map["coverage"]["published_module_functions"], 2);
    assert_eq!(map["coverage"]["support"], 1);
    let row = map["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "main")
        .unwrap();
    assert_eq!(row["docs"][0]["via"], "console_script");
    let output = run(&["scan", folder, "--extractor", "clauses"]);
    assert!(output.status.success());
    let doc: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(doc["coverage"]["methods"]["code"], 2);
    fs::remove_dir_all(dir).unwrap();
}
