//! CodeParity's model-free engine, shared by the CLI and offline evaluation.
#[macro_use]
pub mod scenarios;
pub mod ranking;

use scenarios::{Audit, Repo};
use serde_json::Value;
use std::path::Path;

/// Use the same discovery and checks for regression cases and benchmarks.
pub fn inspect(root: &Path) -> (Repo, Audit) {
    let mut audit = Audit::default();
    let repo = Repo::discover(root, false, &mut audit);
    scenarios::repository::check(&repo, &mut audit);
    scenarios::python::check(&repo, &mut audit);
    scenarios::syntax::check(&repo, &mut audit);
    (repo, audit)
}

/// Build an unfiltered audit report. Enable `comments` only when callers can
/// store source excerpts safely. Check `complete` before using it as a baseline.
pub fn audit(root: &Path, comments: bool) -> Value {
    let (repo, mut audit) = inspect(root);
    audit.report(&repo, comments)
}
