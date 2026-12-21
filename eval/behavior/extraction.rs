//! Dispatch built-in extraction and user-selected protocol 1 executables.
use crate::cli::Action;
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
fn validate(report: &Value) -> Result<()> {
    ensure!(
        report["protocol"] == 1
            && report["coverage"].is_object()
            && report["claims"].is_array()
            && report["findings"].is_array()
            && report["errors"].is_array()
            && report["complete"].is_boolean(),
        "invalid plug-in response, expected protocol 1"
    );
    Ok(())
}

fn relay(stderr: std::process::ChildStderr, progress: &mut crate::progress::Progress) {
    use std::io::{BufRead, BufReader};
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        let step = if line.contains("offloaded ") {
            Some(20)
        } else if let Some(count) = line.strip_prefix("analyze ") {
            count.split_once('/').and_then(|(n, total)| {
                let n = n.parse::<usize>().ok()?;
                let total = total.parse::<usize>().ok()?.max(1);
                Some(22 + (75 * n.min(total) / total) as u8)
            })
        } else if line.starts_with("read ") {
            Some(12)
        } else if line.starts_with("extract ") {
            Some(25)
        } else if line.starts_with("embed ") {
            Some(50)
        } else if line.starts_with("rank ") {
            Some(75)
        } else if line.starts_with("done ") {
            Some(95)
        } else {
            None
        };
        if let Some(step) = step {
            progress.update(step, &line);
        } else if !line.starts_with(|c: char| c.is_ascii_digit()) {
            progress.info(&line);
        }
    }
}

pub fn run(action: Action, progress: &mut crate::progress::Progress) -> Result<()> {
    let Action::Scan {
        root,
        plugin,
        language,
        extractor,
        embedding_device,
        code_first,
        symbol,
        limit,
        ..
    } = action
    else {
        unreachable!()
    };
    let root = root.canonicalize().context("cannot open scan root")?;
    ensure!(root.is_dir(), "expected a folder");
    let request = json!({"protocol":1,"root":root,"limit":limit,
        "code_first":code_first,"symbols":symbol,
        "embedding_device":embedding_device.unwrap_or(crate::cli::EmbeddingDevice::Cpu).to_possible_value().unwrap().get_name(),
        "language":language.unwrap_or(crate::cli::Language::Auto).to_possible_value().unwrap().get_name(),
        "extractor":extractor.unwrap_or(crate::cli::Extractor::Rules).to_possible_value().unwrap().get_name()});

    let report = if let Some(path) = plugin {
        external(&path, &request, progress)?
    } else {
        crate::behavior::run(&request)?
    };
    validate(&report)?;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &report)?;
    writeln!(out)?;
    ensure!(
        report["errors"].as_array().unwrap().is_empty(),
        "plug-in reported operational errors"
    );
    Ok(())
}

fn external(
    path: &Path,
    request: &Value,
    progress: &mut crate::progress::Progress,
) -> Result<Value> {
    let mut cmd = Command::new(
        path.canonicalize()
            .context("cannot locate explicit plug-in")?,
    );
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting plug-in, see eval/behavior/README.md")?;
    let sent = child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(request)?);
    let stderr = child.stderr.take().unwrap();
    let output = std::thread::scope(|scope| {
        scope.spawn(|| relay(stderr, progress));
        child.wait_with_output()
    })?;
    ensure!(
        output.status.success(),
        "plug-in exited with {}",
        output.status
    );
    sent?;
    let report: Value = serde_json::from_slice(&output.stdout).context("reading plug-in JSON")?;
    Ok(report)
}
