use crate::progress::ProgressMode;
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser)]
pub struct Args {
    #[command(subcommand)]
    pub cmd: Action,
    #[arg(long, global = true, value_enum, default_value = "off")]
    pub progress: ProgressMode,
}

#[derive(Subcommand)]
pub enum Action {
    /// Extract behavioral claims and retrieve evidence from a working tree.
    Scan {
        #[arg(default_value = ".")]
        root: PathBuf,
        /// Explicit trusted executable. Reads one JSON request and returns one JSON report.
        #[arg(long)]
        plugin: Option<PathBuf>,
        #[arg(long, value_enum)]
        language: Option<Language>,
        #[arg(long, value_enum)]
        extractor: Option<Extractor>,
        /// ONNX embedding provider. Core ML may partition work between CPU and GPU.
        #[arg(long, value_enum)]
        embedding_device: Option<EmbeddingDevice>,
        /// Start from functions, categorize them and map evidence in both directions.
        #[arg(long)]
        code_first: bool,
        /// Restrict the code-first output to these function names (repeatable).
        #[arg(long, requires = "code_first")]
        symbol: Vec<String>,
        /// Limit processed sentences or displayed functions in code-first mode.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Run a bounded offline second pass over a scan report or list of review items.
    Analyze {
        input: PathBuf,
        /// Trusted local llama-server executable.
        #[arg(long)]
        server: PathBuf,
        /// Local GGUF file.
        #[arg(long)]
        model: PathBuf,
        #[arg(long, value_enum, default_value = "auto")]
        device: Device,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Describe functions from a code-first report and check their line references.
        #[arg(long, conflicts_with_all = ["extract", "independent"])]
        describe: bool,
        /// Compare documentation to code and tests in separate prompts.
        #[arg(long, conflicts_with = "extract")]
        independent: bool,
        /// Instead test span extraction on a JSON string array.
        #[arg(long)]
        extract: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Device {
    Auto,
    Cpu,
    Metal,
}
#[derive(Clone, Copy, ValueEnum)]
pub enum EmbeddingDevice {
    Cpu,
    Coreml,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Language {
    Auto,
    Rust,
    Java,
    Python,
}
#[derive(Clone, Copy, ValueEnum)]
pub enum Extractor {
    Rules,
    Clauses,
    Gliner,
    Both,
}
