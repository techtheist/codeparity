use codeparity::{ranking, scenarios};
mod cache;
mod cli;
mod dismissals;
mod gate;
mod grouping;
mod history;
mod inference;
mod inspect;
mod mcp;
mod models;
mod progress;
mod render;
mod review;
pub mod revisions;
mod runtime;
mod terminal;

use anyhow::{Result, ensure};
use clap::Parser;
use cli::{Action, Args, ReviewFormat};
use progress::Progress;
use runtime::Paths;
use std::process::ExitCode;

fn main() -> Result<ExitCode> {
    // ONNX Runtime can create :memory:.ses before its environment API can
    // disable telemetry. Opt out before loading the shared library.
    // SAFETY: this is the first operation in the single-threaded executable.
    unsafe { std::env::set_var("ORT_DISABLE_TELEMETRY", "1") };
    let args = Args::parse();
    let interactive_review = match &args.cmd {
        Action::Review { workspace, .. } => matches!(
            workspace.report.format,
            None | Some(ReviewFormat::Text | ReviewFormat::Markdown)
        ),
        _ => false,
    };
    let mode = args.progress.resolve(interactive_review);
    let mut progress = Progress::new(mode, None);
    let paths = Paths::new(args.cache_retention_days)?;
    cache::cleanup(&paths);
    let (workspace, analysis) = match args.cmd {
        Action::Dismiss { root, ids, reason } => {
            let _cache_guard = cache::reading(&paths)?;
            dismissals::record(&paths, &root, &ids, &reason, &mut progress)?;
            return Ok(ExitCode::SUCCESS);
        }
        Action::Scan {
            ref workspace,
            ref options,
        } => {
            ensure!(
                !(options.comment_map || options.links)
                    || workspace.report.format == Some(ReviewFormat::Json),
                "--comment-map and --links require --format json"
            );
            progress.info(&format!(
                "CodeParity · static scan · cache {}",
                paths.cache.display()
            ));
            (workspace, review::Mode::Scan(options))
        }
        Action::Review {
            ref workspace,
            ref config,
        } => {
            ensure!(
                config.limit > 0,
                "review requires a positive --limit. Use codeparity scan for static analysis."
            );
            progress.info(&format!(
                "CodeParity · models {} · cache {}",
                paths.models.display(),
                paths.cache.display()
            ));
            (workspace, review::Mode::Assisted(config))
        }
        Action::Mcp {
            root,
            config,
            revisions,
        } => {
            mcp::serve(paths, root, config, revisions, mode)?;
            return Ok(ExitCode::SUCCESS);
        }
        Action::Doctor { config } => {
            progress.update(5, "Checking local inference options");
            let plan = models::probe(&config)?;
            let report = serde_json::to_string_pretty(&plan.status(&paths))?;
            progress.update(100, "Device check complete");
            println!("{report}");
            return Ok(ExitCode::SUCCESS);
        }
    };
    let cli::Workspace {
        root,
        revisions,
        index,
        report,
    } = workspace;
    ensure!(
        report.format.unwrap_or(ReviewFormat::Markdown) == ReviewFormat::Markdown
            || !(report.full || report.output.is_some()),
        "--full and --output require Markdown"
    );
    let _cache_guard = cache::reading(&paths)?;
    let mut reports = Vec::new();
    if revisions.base.is_none() && revisions.commit.is_empty() {
        reports.push(review::run(
            &paths,
            root,
            index,
            analysis,
            &mut progress,
            None,
        )?);
    } else {
        for i in 0..revisions.commit.len().max(1) {
            let snapshot = revisions.snapshot(root, revisions.commit.get(i).map(String::as_str))?;
            let mut step = Progress::new(mode, None);
            reports.push(review::run(
                &paths,
                root,
                index,
                analysis,
                &mut step,
                Some(&snapshot),
            )?);
        }
    }
    history::publish(&paths, root, &mut reports, |rows| {
        review::print(rows, report)
    })?;
    ensure!(
        reports.iter().all(|r| r["complete"] == true),
        "static analysis incomplete"
    );
    if let review::Mode::Scan(options) = analysis
        && !options.gate.accepts(&reports, mode)?
    {
        return Ok(ExitCode::from(3));
    }
    Ok(ExitCode::SUCCESS)
}
