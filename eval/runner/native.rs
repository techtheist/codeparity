//! One process per evaluation worker amortizes grammar and regex setup across small fixtures.
use anyhow::{Result, ensure};
use codeparity::ranking;
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};

fn main() -> Result<()> {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let (root, details): (PathBuf, bool) = serde_json::from_str(&line?)?;
        ensure!(root.is_dir(), "invalid evaluation root");
        let report = if details {
            let (repo, mut audit) = codeparity::inspect(&root);
            let mut report = audit.report(&repo, true);
            report["eligible"] = ranking::candidates(&repo, &audit, None).len().into();
            report
        } else {
            codeparity::audit(&root, false)
        };
        serde_json::to_writer(&mut out, &report)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
