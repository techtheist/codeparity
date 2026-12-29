//! Apply optional CI limits to the completed reports, after filtering and output.
use crate::progress::ProgressMode;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

#[derive(clap::Args, Default, PartialEq)]
#[command(next_help_heading = "CI gate")]
pub struct Gate {
    /// Fail if the number of reported static findings exceeds this limit.
    #[arg(long, value_name = "COUNT")]
    max_findings: Option<usize>,
    /// Require this percentage of product functions to be resolved (whole number, 0–100).
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(0..=100))]
    min_evidence_resolution: Option<u8>,
}

impl Gate {
    /// Check each snapshot separately so a passing commit cannot mask a failing one.
    pub fn accepts(&self, reports: &[Value], progress: ProgressMode) -> Result<bool> {
        if self == &Self::default() {
            return Ok(true);
        }
        let mut passed = true;
        for (i, report) in reports.iter().enumerate() {
            let (ok, details) = self.evaluate(report)?;
            passed &= ok;
            let status = if ok { "passed" } else { "failed" };
            let snapshot = if reports.len() > 1 {
                format!(" (snapshot {})", i + 1)
            } else {
                String::new()
            };
            let message = format!("CI gate {status}{snapshot} · {details}");
            if progress == ProgressMode::Json {
                eprintln!(
                    "{}",
                    json!({"event":"gate", "passed":ok, "message":message})
                );
            } else {
                eprintln!("{message}");
            }
        }
        Ok(passed)
    }

    /// Compare raw counts, including when the displayed percentage rounds up to the minimum.
    fn evaluate(&self, report: &Value) -> Result<(bool, String)> {
        let mut passed = true;
        let mut details = Vec::new();
        if let Some(max) = self.max_findings {
            let count = report["findings"]
                .as_array()
                .context("missing findings")?
                .len();
            passed &= count <= max;
            details.push(format!("findings {count} (max {max})"));
            if let Some(dismissed) = report["dismissed"].as_array() {
                details.push(format!("dismissed references {}", dismissed.len()));
            }
        }
        if let Some(min) = self.min_evidence_resolution {
            let metric = &report["health"]["metrics"]["resolution"];
            let matched = metric["matched"]
                .as_u64()
                .context("missing resolution count")?;
            let total = metric["total"].as_u64().context("missing product count")?;
            ensure!(matched <= total, "invalid evidence resolution");
            passed &= total > 0 && u128::from(matched) * 100 >= u128::from(total) * u128::from(min);
            let actual = if total == 0 {
                "n/a (no product functions)".to_owned()
            } else {
                let percent = matched as f64 * 100.0 / total as f64;
                format!("{percent:.2}% ({matched}/{total})")
            };
            details.push(format!("evidence resolution {actual} (min {min}%)"));
        }
        Ok((passed, details.join(" · ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_exact_counts_at_the_resolution_boundary() -> Result<()> {
        let gate = Gate {
            min_evidence_resolution: Some(60),
            ..Gate::default()
        };
        let report = |matched, total| json!({"health":{"metrics":{"resolution":{ "matched":matched, "total":total }}}});
        assert!(gate.evaluate(&report(3, 5))?.0);
        assert!(!gate.evaluate(&report(1499, 2500))?.0); // 59.96% displays as 60.0%.
        assert!(!gate.evaluate(&report(0, 0))?.0);
        assert!(gate.evaluate(&report(6, 5)).is_err());
        assert!(gate.evaluate(&json!({})).is_err());
        Ok(())
    }

    #[test]
    fn every_report_must_meet_the_finding_limit() -> Result<()> {
        let gate = Gate {
            max_findings: Some(1),
            ..Gate::default()
        };
        let one = json!({"findings":[{}]});
        let two = json!({"findings":[{},{}]});
        assert!(gate.evaluate(&one)?.0);
        assert!(!gate.accepts(&[two, one], ProgressMode::Plain)?);
        Ok(())
    }
}
