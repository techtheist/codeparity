//! The scan and review commands share discovery, comparisons, fingerprints and filters.
//! Apply view filters only after the unfiltered snapshot has been cached.
use crate::{
    cli::ScanOptions,
    progress::Progress,
    ranking,
    revisions::Snapshot,
    runtime,
    scenarios::{self, Audit, Repo},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Default)]
struct Filter {
    paths: BTreeSet<PathBuf>,
    previous: Option<BTreeSet<String>>,
    new_only: bool,
}
impl Filter {
    fn load(opts: &ScanOptions, tracked_only: bool) -> Result<Self> {
        let mut paths = BTreeSet::new();
        for name in &opts.changed {
            let path = Path::new(name);
            ensure!(
                !path.is_absolute()
                    && path
                        .components()
                        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
                    && path.file_name().is_some(),
                "expected repo-relative files for --changed"
            );
            paths.insert(
                path.components()
                    .filter(|c| *c != Component::CurDir)
                    .collect(),
            );
        }
        let previous = opts
            .baseline
            .as_deref()
            .map(|p| baseline(p, tracked_only))
            .transpose()
            .context("Invalid scan filter or baseline")?;
        Ok(Self {
            paths,
            previous,
            new_only: opts.new_only,
        })
    }
    /// Restrict the visible findings after indexing. Evidence coverage still describes the full snapshot.
    fn apply(&self, r: &mut Value) {
        let rows = r["findings"].as_array_mut().unwrap();
        rows.retain_mut(|f| {
            if !self.paths.is_empty()
                && !f["evidence"].as_array().unwrap().iter().any(|e| {
                    let path = e["path_at_head"]
                        .as_str()
                        .or_else(|| e["path"].as_str())
                        .unwrap();
                    self.paths.contains(Path::new(path))
                })
            {
                return false;
            }
            if let Some(previous) = &self.previous {
                let existing = previous.contains(f["fingerprint"].as_str().unwrap());
                if existing && self.new_only {
                    return false;
                }
                f["state"] = json!(if existing { "existing" } else { "new" });
            }
            true
        });
        let len = rows.len();
        if self.new_only || !self.paths.is_empty() {
            r["filtered"] = json!(true);
            if r["coverage"]["context_findings"].is_null() {
                r["coverage"]["context_findings"] = r["coverage"]["total_findings"].clone();
            }
            r["coverage"]["total_findings"] = json!(len);
        }
    }
}
/// Reject partial or filtered reports, since their missing fingerprints could look like new findings.
fn baseline(path: &Path, tracked_only: bool) -> Result<BTreeSet<String>> {
    let data: Value = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        (data["schema"] == "audit/1" || data["schema"] == "review/1")
            && data["scope"].is_null()
            && data["complete"] == true
            && data["filtered"] == false,
        "expected a complete, unfiltered JSON baseline"
    );
    ensure!(
        (data["tracked_only"] == true) == tracked_only,
        "baseline must use the same --tracked-only setting"
    );
    let items = data["findings"]
        .as_array()
        .context("missing baseline findings")?;
    let keys: BTreeSet<_> = items
        .iter()
        .filter_map(|v| v["fingerprint"].as_str())
        .filter(|s| s.len() == 64)
        .map(str::to_owned)
        .collect();
    ensure!(
        keys.len() == items.len() && data["coverage"]["total_findings"] == keys.len(),
        "invalid or incomplete baseline fingerprints"
    );
    Ok(keys)
}
pub fn scan(
    root: &Path,
    revision: Option<&Snapshot>,
    cache: &Path,
    index: &crate::cli::IndexOptions,
    options: Option<&ScanOptions>,
    p: &mut Progress,
) -> Result<Value> {
    let filters = options
        .map(|opts| Filter::load(opts, index.tracked_only))
        .transpose()?
        .unwrap_or_default();
    let links = options.is_some_and(|o| o.links);
    let notes = options.is_some_and(|o| o.comment_map);
    p.update(12, "Reading source and documentation");
    let mut a = Audit::default();
    let tracked = index
        .tracked_only
        .then(|| crate::revisions::tracked_paths(root))
        .transpose()?;
    let mut repo = Repo::discover_scoped(root, true, &mut a, tracked);
    if let Some(rev) = revision {
        repo.scope = rev.scope.clone();
        repo.old = Some(rev.old.clone());
    }
    // Linked JSON, manifests and missing targets can change without a change in the source list.
    scenarios::repository::check(&repo, &mut a);
    scenarios::python::check(&repo, &mut a);
    let apply_view = |repo: &Repo, report: &mut Value| -> Result<()> {
        if index.tracked_only {
            report["tracked_only"] = json!(true);
        }
        filters.apply(report);
        crate::dismissals::apply(repo, report, options.is_some_and(|o| o.no_dismissals))
    };
    let mut h = Sha256::new();
    h.update(env!("SCAN_ID"));
    h.update([u8::from(index.tracked_only)]);
    h.update(serde_json::to_vec(&(
        &repo.scope,
        &repo.lockfiles,
        a.report(&repo, false),
    ))?);
    let mut hashes = BTreeMap::new();
    for (path, text) in repo.files.iter().chain(&repo.auxiliary) {
        let hash = runtime::hash(text.as_bytes());
        h.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
        h.update(hash.as_bytes());
        hashes.insert(path, hash);
    }
    let key = format!("{:x}", h.finalize());
    if !index.refresh
        && !notes
        && !links
        && a.errors.is_empty()
        && let Ok(bytes) = fs::read(cache)
        && let Ok(mut old) = serde_json::from_slice::<Value>(&bytes)
        && old["key"] == key
        && old["report"]["complete"] == true
        && old["report"]["findings"].is_array()
        && old["packets"].is_array()
        && old["ranks"].is_array()
    {
        p.update(35, "Reused matching syntax and comment index");
        old["hit"] = json!(true);
        apply_view(&repo, &mut old["report"])?;
        return Ok(old);
    }
    p.update(
        21,
        &format!(
            "Checking syntax and comment attachments across {} files",
            repo.files.len()
        ),
    );
    scenarios::syntax::check(&repo, &mut a);
    let changes = ranking::changed_lines(&repo);
    let candidates = ranking::collect_candidates(&repo, &a);
    scenarios::syntax::health(&repo, &mut a, &candidates);
    let mut packets = ranking::order(candidates, changes.as_ref());
    let mut report = a.report(&repo, false);
    if let Some(changes) = changes {
        let paths = changes.keys().map(PathBuf::from).collect();
        if changes.is_empty() {
            report["findings"] = json!([]);
        }
        Filter {
            paths,
            ..Default::default()
        }
        .apply(&mut report);
        report["filtered"] = json!(true);
        report["coverage"]["context_findings"] = json!(a.items.len());
        report["coverage"]["total_findings"] = json!(report["findings"].as_array().unwrap().len());
        report["scope"] = repo.scope.clone();
        report["scope"]["changed_files"] = json!(changes.len());
        report["scope"]["indexed_changes"] = json!(
            changes
                .keys()
                .filter(|k| hashes.contains_key(&PathBuf::from(k)))
                .count()
        );
    }
    report["health"] = a.health.take();
    for metric in ["product_candidates", "product_links"] {
        report["coverage"][metric] = report["health"][metric].clone();
    }
    report["coverage"]["linked_contracts"] = json!(a.links.len());
    report.as_object_mut().unwrap().remove("links");
    let ranks: Vec<_> = packets
        .iter_mut()
        .map(|p| p.as_object_mut().unwrap().remove("rank").unwrap())
        .collect();
    let cited: BTreeSet<_> = packets
        .iter()
        .flat_map(|p| {
            ["path", "code_path"]
                .into_iter()
                .filter_map(|k| p[k].as_str().map(Path::new))
        })
        .collect();
    hashes.retain(|p, _| cited.contains(p.as_path()));
    let mut result = json!({"key":key,"report":report,"eligible":packets.len(),"packets":packets,"ranks":ranks,"file_hashes":hashes,"hit":false});
    if a.errors.is_empty() {
        runtime::save(cache, &serde_json::to_vec(&result)?)?;
    }
    if notes {
        result["report"]["comment_map"] = Value::Array(a.comment_map);
    }
    if links {
        result["report"]["links"] = Value::Array(a.links);
    }
    apply_view(&repo, &mut result["report"])?;
    p.update(
        35,
        &format!("Ranked {} distinct evidence pairs", packets.len()),
    );
    Ok(result)
}
