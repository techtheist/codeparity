//! Optional research runner. Reuse the same local model and Git handling as the CLI.
use clap::Parser;
use cli::{Action, Args};
use codeparity::{ranking, scenarios};
use progress::Progress;

mod analyze;
mod behavior;
mod cli;
mod embedding;
mod extraction;
#[path = "../../src/inference/mod.rs"]
pub mod inference;
#[path = "../../src/progress.rs"]
pub mod progress;
#[path = "../../src/revisions.rs"]
pub mod revisions;
#[path = "../../src/runtime.rs"]
pub mod runtime;

fn main() -> anyhow::Result<()> {
    // SAFETY: disable telemetry before starting threads or loading ONNX Runtime.
    unsafe { std::env::set_var("ORT_DISABLE_TELEMETRY", "1") };
    let args = Args::parse();
    let mut progress = Progress::new(args.progress.resolve(false), None);
    match args.cmd {
        Action::Scan { .. } => extraction::run(args.cmd, &mut progress)?,
        Action::Analyze { .. } => analyze::run(args.cmd, &mut progress)?,
    }
    progress.update(100, "Complete");
    Ok(())
}
