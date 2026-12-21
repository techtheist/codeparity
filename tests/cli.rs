use serde_json::Value;
use std::{fs, process::Command};

fn run(args: &[&str]) -> std::process::Output {
    let home = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_codeparity"))
        .env("CODEPARITY_HOME", home.path())
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn missing_root_is_an_operational_error() {
    let out = run(&["scan", "___no_such_project___"]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}

#[test]
fn scan_only_accepts_static_options() {
    for command in ["audit", "analyze"] {
        assert_eq!(run(&[command, "--help"]).status.code(), Some(2));
    }
    for flag in [
        "--offline",
        "--behavior",
        "--code-first",
        "--extractor",
        "--language",
        "--embedding-device",
        "--symbol",
        "--plugin",
        "--limit",
    ] {
        let out = run(&["scan", ".", flag]);
        assert_eq!(out.status.code(), Some(2), "{flag}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("unexpected argument"),
            "{flag}"
        );
    }
}

#[test]
fn structured_reports_are_quiet_by_default() {
    let repo = tempfile::tempdir().unwrap();
    let folder = repo.path().to_str().unwrap();
    for args in [
        &["scan", folder, "--format", "json"][..],
        &["scan", folder, "--format", "sarif"],
        &[
            "review",
            folder,
            "--offline",
            "--device",
            "cpu",
            "--format",
            "json",
        ],
        &["doctor", "--device", "cpu"],
    ] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap();
    }
}

#[test]
fn doctor_checks_the_explicit_cpu_library_without_loading_it() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("runtime");
    let probe = || {
        let out = Command::new(env!("CARGO_BIN_EXE_codeparity"))
            .env("CODEPARITY_HOME", dir.path())
            .env("ORT_DYLIB_PATH", &library)
            .args(["doctor", "--device", "cpu"])
            .output()
            .unwrap();
        assert!(out.status.success());
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert!(
        probe()["onnx_runtime"]["error"]
            .as_str()
            .unwrap()
            .contains("ORT_DYLIB_PATH")
    );
    fs::write(&library, b"placeholder").unwrap();
    assert_eq!(probe()["onnx_runtime"]["path"], library.to_str().unwrap());
}

#[test]
fn scan_emits_sarif_and_baseline_delta() {
    let dir = std::env::temp_dir().join(format!("codeparity-scan-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let folder = dir.to_str().unwrap();
    fs::write(dir.join("README.md"), "[Inventory](items.json) has 3 items").unwrap();
    fs::write(dir.join("items.json"), r#"{"items":[]}"#).unwrap();
    let result = run(&["scan", folder, "--format", "json"]);
    assert!(result.status.success());
    let baseline = dir.join("baseline.json");
    fs::write(&baseline, result.stdout).unwrap();
    let output = run(&[
        "scan",
        folder,
        "--format",
        "json",
        "--baseline",
        baseline.to_str().unwrap(),
        "--new-only",
    ]);
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["findings"].as_array().unwrap().is_empty());
    let output = run(&[
        "scan",
        folder,
        "--format",
        "sarif",
        "--changed",
        "items.json",
    ]);
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["runs"][0]["results"][0]["ruleId"], "linked-count");
    fs::write(dir.join("bad.py"), "def broken(").unwrap();
    let output = run(&["scan", folder, "--format", "json"]);
    assert!(!output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["complete"], false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scan_gate_counts_filtered_findings_and_preserves_json() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("README.md"), "[Guide](missing.md)").unwrap();
    fs::write(root.join("lib.rs"), "pub fn start() {}").unwrap();
    let scan = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_codeparity"))
            .env("CODEPARITY_HOME", dir.path().join("home"))
            .arg("scan")
            .arg(&root)
            .args(["--format", "json", "--progress", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    let ungated = scan(&[]);
    assert!(ungated.status.success());
    let baseline = dir.path().join("base.json");
    fs::write(&baseline, ungated.stdout).unwrap();

    let blocked = scan(&["--max-findings", "0", "--min-evidence-resolution", "100"]);
    assert_eq!(blocked.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(report["complete"], true);
    assert_eq!(report["findings"][0]["rule"], "doc-link-missing");
    let messages = String::from_utf8(blocked.stderr).unwrap();
    let gate: Value = serde_json::from_str(messages.lines().last().unwrap()).unwrap();
    assert_eq!(gate["event"], "gate");
    assert_eq!(gate["passed"], false);

    let filtered = scan(&[
        "--baseline",
        baseline.to_str().unwrap(),
        "--new-only",
        "--max-findings",
        "0",
        "--min-evidence-resolution",
        "100",
    ]);
    assert!(filtered.status.success());
    let result: Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert_eq!(result["findings"], serde_json::json!([]));
    assert_eq!(result["health"]["metrics"]["resolution"]["total"], 1);

    fs::write(root.join("broken.py"), "def broken(").unwrap();
    let incomplete = scan(&["--max-findings", "0"]);
    assert_eq!(incomplete.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&incomplete.stdout).unwrap();
    assert_eq!(report["complete"], false);
}

#[test]
fn scan_gate_resolves_ambiguous_names_with_attached_docs() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let gate = |min: &str| {
        Command::new(env!("CARGO_BIN_EXE_codeparity"))
            .env("CODEPARITY_HOME", dir.path().join("home"))
            .arg("scan")
            .arg(&repo)
            .args(["--max-findings", "0", "--min-evidence-resolution", min])
            .output()
            .unwrap()
    };
    assert_eq!(gate("101").status.code(), Some(2));
    let empty = gate("60");
    assert_eq!(empty.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&empty.stderr).contains("no product functions"));

    fs::write(repo.join("one.rs"), "pub fn open() {}").unwrap();
    fs::write(repo.join("two.rs"), "pub fn open() {}").unwrap();
    let ambiguous = gate("60");
    assert_eq!(ambiguous.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("0/2"));
    fs::write(
        repo.join("one.rs"),
        "/// Open the first store.\npub fn open() {}",
    )
    .unwrap();
    assert!(gate("50").status.success());
    assert_eq!(gate("60").status.code(), Some(3));
    fs::write(
        repo.join("two.rs"),
        "/// Open the second store.\npub fn open() {}",
    )
    .unwrap();
    assert!(gate("100").status.success());
}
