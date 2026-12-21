use clap::ValueEnum;
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Write};

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ProgressMode {
    Auto,
    Plain,
    Json,
    Off,
}

impl ProgressMode {
    /// Show automatic progress only for interactive reviews with both streams on terminals.
    /// Setting the CI variable suppresses it even when the value is empty.
    pub fn resolve(self, interactive_review: bool) -> Self {
        if self == Self::Auto
            && !(interactive_review
                && io::stdout().is_terminal()
                && io::stderr().is_terminal()
                && std::env::var_os("CI").is_none())
        {
            Self::Off
        } else {
            self
        }
    }
}

pub struct Progress {
    mode: ProgressMode,
    token: Option<Value>,
    last: Option<u8>,
}

impl Progress {
    pub fn new(mode: ProgressMode, token: Option<Value>) -> Self {
        Self {
            mode,
            token,
            last: None,
        }
    }

    pub fn info(&self, message: &str) {
        match self.mode {
            ProgressMode::Off => (),
            ProgressMode::Json => eprintln!("{}", json!({"event":"info","message":message})),
            _ => eprintln!("{message}"),
        }
    }

    pub fn update(&mut self, percent: u8, message: &str) {
        let percent = percent.min(100);
        if self.last.is_some_and(|last| percent <= last) {
            return;
        }
        self.last = Some(percent);
        let n = percent as usize / 5;
        let label = format!(
            "[{}{}] {percent:3}% {message}",
            "#".repeat(n),
            "-".repeat(20 - n)
        );
        match self.mode {
            ProgressMode::Off => (),
            ProgressMode::Json => eprintln!(
                "{}",
                json!({"event":"progress","progress":percent,"total":100,"message":message})
            ),
            ProgressMode::Auto => {
                eprint!("\r\x1b[2K{label}");
                if percent == 100 {
                    eprintln!();
                }
            }
            ProgressMode::Plain => eprintln!("{label}"),
        }
        if let Some(token) = &self.token {
            let event = json!({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":token,"progress":percent,"total":100,"message":message}});
            let mut stdout = io::stdout().lock();
            let _ = writeln!(stdout, "{event}");
            let _ = stdout.flush();
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        // Leave the terminal on a fresh line when an interactive review fails early.
        if self.mode == ProgressMode::Auto && self.last.is_some_and(|last| last < 100) {
            eprintln!();
        }
    }
}
