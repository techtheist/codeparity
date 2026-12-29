use crate::progress::ProgressMode;
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

pub const DEFAULT_PAIRS: u32 = 24;

#[derive(clap::Args, Clone)]
pub struct Config {
    /// Maximum new evidence pairs per run. Previously reviewed pairs stay in the report.
    #[arg(long, default_value_t = DEFAULT_PAIRS)]
    pub limit: u32,
    /// Review every eligible pair without a deadline unless --budget-seconds is set.
    #[arg(long, conflicts_with = "limit")]
    pub all: bool,
    /// Continue reviewing uncached pairs (already the default).
    #[arg(long, conflicts_with = "refresh")]
    pub resume: bool,
    /// Soft evidence review deadline in seconds, checked between batches (0 disables).
    #[arg(long, default_value_t = 240, default_value_if("all", "true", "0"))]
    pub budget_seconds: u32,
    /// Prevent managed model downloads. Local endpoint requests are still allowed.
    #[arg(long)]
    pub offline: bool,
    #[command(flatten)]
    pub device_options: DeviceOptions,
}

#[derive(clap::Args, Clone)]
pub struct DeviceOptions {
    /// Use Laya on CPU. Equivalent to --device cpu.
    #[arg(long, conflicts_with = "device")]
    pub cpu: bool,
    /// Local OpenAI-compatible HTTP base URL, e.g. http://localhost:11434/v1 (CODEPARITY_ENDPOINT).
    #[arg(long, conflicts_with_all = ["cpu", "device", "server", "memory_mib"])]
    pub endpoint: Option<crate::inference::endpoint::Base>,
    /// Chat model ID (CODEPARITY_MODEL). Defaults to the first local chat model listed.
    #[arg(long, conflicts_with_all = ["cpu", "device", "server", "memory_mib"])]
    pub model: Option<String>,
    /// Absolute path to a trusted llama-server.
    #[arg(long)]
    pub server: Option<PathBuf>,
    /// Upper bound on usable inference memory, in MiB.
    #[arg(long)]
    pub memory_mib: Option<u64>,
    /// Auto looks for local chat servers, then tries managed GPU and CPU models.
    #[arg(long, value_enum, default_value = "auto")]
    pub device: Backend,
}
impl DeviceOptions {
    pub fn backend(&self) -> Backend {
        if self.cpu { Backend::Cpu } else { self.device }
    }
}

impl Config {
    pub fn pair_limit(&self) -> u32 {
        if self.all { u32::MAX } else { self.limit }
    }
}
#[derive(Clone, Copy, ValueEnum, Debug, PartialEq, Eq)]
pub enum Backend {
    Auto,
    Metal,
    Cuda,
    Cpu,
}

#[derive(Parser)]
#[command(version)]
pub struct Args {
    #[command(subcommand)]
    pub cmd: Action,
    /// Show progress on stderr. Auto shows it only for interactive text reviews.
    #[arg(long, global = true, value_enum, default_value = "auto")]
    pub progress: ProgressMode,
    /// Expire generated cache files after this many days since modification (0 disables cleanup).
    #[arg(
        long,
        global = true,
        env = "CODEPARITY_CACHE_RETENTION_DAYS",
        default_value_t = 60
    )]
    pub cache_retention_days: u32,
}

#[derive(clap::Args)]
pub struct ReportOptions {
    /// The default report shows coverage, changes since the last scan and up to ten findings.
    #[arg(long, value_enum)]
    pub format: Option<ReviewFormat>,
    /// Include the complete checklist in the Markdown report.
    #[arg(long)]
    pub full: bool,
    /// Save a full checklist to a new file and print the summary.
    #[arg(long, short)]
    pub output: Option<PathBuf>,
}

#[derive(clap::Args, Clone)]
pub struct IndexOptions {
    /// Analysis language (currently en only).
    #[arg(long, default_value = "en")]
    pub locale: String,
    /// Rebuild cached results.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(clap::Args)]
pub struct Workspace {
    #[arg(default_value = ".")]
    pub root: PathBuf,
    #[command(flatten)]
    pub revisions: crate::revisions::Revisions,
    #[command(flatten)]
    pub index: IndexOptions,
    #[command(flatten)]
    pub report: ReportOptions,
}

#[derive(clap::Args, Clone)]
pub struct McpOptions {
    /// Disable model calls for all clients of this server.
    #[arg(long, conflicts_with = "all")]
    pub quick: bool,
    #[command(flatten)]
    pub index: IndexOptions,
    #[command(flatten)]
    pub model: Config,
}

#[derive(clap::Args)]
pub struct ScanOptions {
    /// Report all selected references, including those dismissed in this repository.
    #[arg(long)]
    pub no_dismissals: bool,
    /// Compare with an earlier complete JSON report of this project.
    #[arg(long)]
    pub baseline: Option<PathBuf>,
    /// Show only findings absent from the baseline.
    #[arg(long, requires = "baseline")]
    pub new_only: bool,
    /// Include findings touching any of these repo-relative paths (repeatable).
    #[arg(long)]
    pub changed: Vec<String>,
    /// Include source comment text and precise attachment ranges in the JSON report.
    #[arg(long)]
    pub comment_map: bool,
    /// Include individual positive evidence links in the JSON report.
    #[arg(long)]
    pub links: bool,
    #[command(flatten)]
    pub gate: crate::gate::Gate,
}

#[derive(Subcommand)]
pub enum Action {
    /// Record selected doc-path-missing references in .codeparity/dismissals.toml.
    Dismiss {
        /// Reference IDs from the current working-tree scan.
        #[arg(required = true, value_name = "ID")]
        ids: Vec<String>,
        /// Why these paths are intentional.
        #[arg(long)]
        reason: String,
        /// Repository to rescan.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Run offline static checks on a working tree, PR or commit.
    Scan {
        #[command(flatten)]
        workspace: Workspace,
        #[command(flatten)]
        options: ScanOptions,
    },
    /// Run static checks and AI-assisted review of documentation and comments.
    Review {
        #[command(flatten)]
        workspace: Workspace,
        #[command(flatten)]
        config: Config,
    },
    /// Start a stdio MCP server scoped to one trusted workspace.
    Mcp {
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[command(flatten)]
        revisions: crate::revisions::Revisions,
        #[command(flatten)]
        config: McpOptions,
    },
    /// Show cache paths, available devices and memory fit without downloading anything.
    Doctor {
        #[command(flatten)]
        config: DeviceOptions,
    },
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ReviewFormat {
    #[value(alias = "stdout")]
    Text,
    Json,
    Sarif,
    #[value(alias = "md")]
    Markdown,
    Html,
}

#[cfg(test)]
mod tests {
    use super::Args;
    use clap::CommandFactory;

    #[test]
    fn command_arguments_are_consistent() {
        Args::command().debug_assert();
    }
}
