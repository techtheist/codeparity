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

fn path_report(root: &str) -> Value {
    let out = run(&["scan", root, "--format", "json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn dismiss_only_the_selected_reference_across_fresh_checkouts() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().to_str().unwrap();
    let example = "## Example layout\n\nOpen `demo/`.\n";
    let guide = repo.path().join("README.md");
    fs::write(&guide, example).unwrap();
    let raw = path_report(root);
    let id = raw["findings"][0]["evidence"][0]["dismiss_id"]
        .as_str()
        .unwrap();
    let short = &id[..12];
    let text = run(&["scan", root]);
    assert!(String::from_utf8_lossy(&text.stdout).contains(short));
    let out = run(&[
        "dismiss",
        short,
        "--root",
        root,
        "--reason",
        "Illustrative folder",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // A clean runner needs only the tracked files, even with CRLF and a line shift.
    let clone = tempfile::tempdir().unwrap();
    let root = clone.path().to_str().unwrap();
    let config = ".codeparity/dismissals.toml";
    fs::create_dir(clone.path().join(".codeparity")).unwrap();
    fs::copy(repo.path().join(config), clone.path().join(config)).unwrap();
    let guide = clone.path().join("README.md");
    fs::write(
        &guide,
        format!("Intro\r\n{}", example.replace('\n', "\r\n")),
    )
    .unwrap();
    let gate = run(&["scan", root, "--max-findings", "0", "--format", "json"]);
    assert!(gate.status.success());
    let filtered: Value = serde_json::from_slice(&gate.stdout).unwrap();
    assert_eq!(
        filtered["dismissed"][0]["entry"]["reason"],
        "Illustrative folder"
    );
    assert_eq!(filtered["dismissed"][0]["line"], 4);
    assert_eq!(filtered["filtered"], true);
    assert_eq!(filtered["coverage"]["total_findings"], 0);
    assert_eq!(filtered["coverage"]["context_findings"], 1);
    assert_eq!(filtered["health"]["metrics"], raw["health"]["metrics"]);
    let base = clone.path().join("baseline.json");
    fs::write(&base, gate.stdout).unwrap();
    let baseline = ["scan", root, "--baseline", base.to_str().unwrap()];
    assert_eq!(run(&baseline).status.code(), Some(1));
    let complete = run(&["scan", root, "--no-dismissals", "--format", "json"]);
    fs::write(&base, complete.stdout).unwrap();
    assert!(run(&baseline).status.success());
    let audit = run(&["scan", root, "--no-dismissals", "--max-findings", "0"]);
    assert_eq!(audit.status.code(), Some(3));

    // The second citation has the same fingerprint as the dismissed one.
    fs::write(
        &guide,
        format!("{example}\n## Setup\n\nOpen `demo/`.\nOpen `config/`."),
    )
    .unwrap();
    let out = run(&["scan", root, "--max-findings", "0", "--format", "json"]);
    assert_eq!(out.status.code(), Some(3));
    let mixed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(mixed["coverage"]["total_findings"], 2);
    let demo = mixed["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["subject"] == "demo")
        .unwrap();
    assert_eq!(demo["fingerprint"], raw["findings"][0]["fingerprint"]);
    assert_eq!(demo["evidence"].as_array().unwrap().len(), 1);
    assert_eq!(demo["evidence"][0]["line"], 7);
    assert_ne!(demo["evidence"][0]["dismiss_id"], id);
    let sarif = run(&["scan", root, "--format", "sarif"]);
    let sarif: Value = serde_json::from_slice(&sarif.stdout).unwrap();
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .any(|r| r["locations"][0]["physicalLocation"]["region"]["startLine"] == 7)
    );
    for changed in [
        example.replace("Open", "Inspect"),
        example.replace("demo/", "new/"),
        example.replace("Example layout", "Setup"),
    ] {
        fs::write(&guide, changed).unwrap();
        let reopened = path_report(root);
        assert_eq!(reopened["coverage"]["total_findings"], 1);
        assert_eq!(reopened["unused_dismissals"][0]["id"], id);
    }
    fs::write(&guide, format!("{example}Open `demo/`.\n")).unwrap();
    let ambiguous = path_report(root);
    let sites = ambiguous["findings"][0]["evidence"].as_array().unwrap();
    assert_eq!(sites.len(), 2);
    assert!(sites.iter().all(|e| e.get("dismiss_id").is_none()));
    assert!(
        !run(&["dismiss", short, "--root", root, "--reason", "ambiguous"])
            .status
            .success()
    );
    fs::write(&guide, example).unwrap();
    fs::create_dir(clone.path().join("demo")).unwrap();
    let resolved = path_report(root);
    assert_eq!(resolved["coverage"]["total_findings"], 0);
    assert_eq!(resolved["unused_dismissals"][0]["id"], id);
}

#[test]
fn dismiss_batches_are_atomic_and_reapplied_on_cache_hits() {
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = repo.path().to_str().unwrap();
    let config = repo.path().join(".codeparity/dismissals.toml");
    fs::write(
        repo.path().join("README.md"),
        "Open `one/` and `two/`.\n[Guide](missing.md)",
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_codeparity"))
            .env("CODEPARITY_HOME", home.path())
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    let scan = || invoke(&["scan", ".", "--format", "json"]);
    let before: Value = serde_json::from_slice(&scan().stdout).unwrap();
    let ids: Vec<_> = before["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["evidence"][0]["dismiss_id"].as_str())
        .collect();
    assert_eq!(ids.len(), 2);
    let broken = repo.path().join("broken.py");
    fs::write(&broken, "def broken(").unwrap();
    assert!(
        !invoke(&["dismiss", ids[0], "--reason", "Example"])
            .status
            .success()
    );
    assert!(!config.exists());
    fs::remove_file(broken).unwrap();
    for args in [
        vec!["dismiss", ids[0], "000000000000", "--reason", "Examples"],
        vec!["dismiss", ids[0], ids[0], "--reason", "Examples"],
        vec!["dismiss", ids[0], "--reason", " "],
    ] {
        assert!(!invoke(&args).status.success());
        assert!(!config.exists());
    }
    assert!(
        invoke(&["dismiss", ids[0], ids[1], "--reason", "Examples"])
            .status
            .success()
    );
    let after: Value = serde_json::from_slice(&scan().stdout).unwrap();
    assert_eq!(after["cache"]["index_hit"], true);
    assert_eq!(after["dismissed"].as_array().unwrap().len(), 2);
    assert_eq!(after["coverage"]["total_findings"], 1);
    assert_eq!(after["findings"][0]["rule"], "doc-link-missing");
    fs::write(&config, "version = 99").unwrap();
    assert_eq!(scan().status.code(), Some(1));
    assert!(invoke(&["scan", "--no-dismissals"]).status.success());
    fs::remove_file(config).unwrap();
    let restored: Value = serde_json::from_slice(&scan().stdout).unwrap();
    assert_eq!(restored["cache"]["index_hit"], true);
    assert_eq!(restored["findings"], before["findings"]);
}

#[cfg(unix)]
#[test]
fn dismissals_never_follow_symlinks() {
    let repo = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = repo.path().to_str().unwrap();
    fs::write(repo.path().join("README.md"), "Open `app/`.").unwrap();
    let raw = path_report(root);
    let id = raw["findings"][0]["evidence"][0]["dismiss_id"]
        .as_str()
        .unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path().join(".codeparity")).unwrap();
    assert!(!run(&["scan", root]).status.success());
    assert!(
        !run(&["dismiss", id, "--root", root, "--reason", "demo"])
            .status
            .success()
    );
    assert!(!outside.path().join("dismissals.toml").exists());
}

#[test]
fn invalid_option_combinations_are_usage_errors() {
    for args in [
        &["scan", "--links"][..],
        &["scan", "--comment-map", "--format", "text"],
        &["scan", "--format", "json", "--full"],
        &["review", "--limit", "0"],
        &["scan", "--tracked-only", "--base", "HEAD"],
        &["mcp", "--commit", "a,b"],
    ] {
        let result = run(args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn identical_inline_targets_have_no_dismiss_id() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().to_str().unwrap();
    fs::write(
        repo.path().join("README.md"),
        "Open `demo/`, then open `demo/` and `other/`.",
    )
    .unwrap();
    let report = path_report(root);
    let rows = report["findings"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let site = &row["evidence"][0];
        assert_eq!(site["dismiss_id"].is_string(), row["subject"] == "other");
    }
}

#[test]
fn native_nested_rules_and_workflows_are_discovered() {
    let repo = tempfile::tempdir().unwrap();
    for (file, contents) in [
        (".github/workflows/ci.yml", "steps:\n  - run: npm test\n"),
        (
            ".cursor/rules/all.mdc",
            "---\nalwaysApply: true\n---\nUse `pnpm`.\n",
        ),
        (
            ".windsurf/rules/all.md",
            "---\ntrigger: always_on\n---\nUse `pnpm`.\n",
        ),
    ] {
        let path = repo.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let mut audit = codeparity::scenarios::Audit::default();
    let index = codeparity::scenarios::Repo::discover(repo.path(), true, &mut audit);
    assert_eq!(index.auxiliary.len(), 3);
}

#[test]
fn clap_scan_handles_default_binary_and_environment_option() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().to_str().unwrap();
    fs::create_dir(repo.path().join("src")).unwrap();
    fs::write(
        repo.path().join("src/main.rs"),
        include_str!("../src/cli.rs"),
    )
    .unwrap();
    fs::write(
        repo.path().join("src/gate.rs"),
        include_str!("../src/gate.rs"),
    )
    .unwrap();
    fs::write(
        repo.path().join("src/revisions.rs"),
        include_str!("../src/revisions.rs"),
    )
    .unwrap();
    let manifest = include_str!("../Cargo.toml");
    let cargo = repo.path().join("Cargo.toml");
    fs::write(&cargo, manifest).unwrap();
    fs::write(repo.path().join("README.md"),
      "```sh\ncodeparity retired .\ncodeparity scan . --retired # bad\ncodeparity scan . --tracked-only\n```").unwrap();
    let report = path_report(root);
    let rules = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["rule"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rules, ["rust-command-flag", "rust-command-subcommand"]);
    fs::write(
        cargo,
        manifest.replace(
            "default-run = \"codeparity\"",
            "default-run = \"codeparity-research\"",
        ),
    )
    .unwrap();
    assert_eq!(path_report(root)["findings"], serde_json::json!([]));
}
