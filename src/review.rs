use crate::{
    cli::{Config, DEFAULT_PAIRS, IndexOptions, ReviewFormat, ScanOptions},
    inference::{Engine, cpu::Laya, server::Session},
    models::{self, Attempt, Route},
    progress::Progress,
    revisions::Snapshot,
    runtime::{self, Paths},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

struct Review<'a> {
    paths: &'a Paths,
    config: &'a Config,
}

/// The CLI keeps every current assessment. MCP callers can request only the next page.
#[derive(Clone, Copy, PartialEq)]
enum Selection {
    Cumulative,
    Page,
    Replay,
}

#[derive(Clone, Default)]
struct Batch<'a> {
    packets: Vec<&'a Value>,
    rows: Vec<Value>,
    indices: Vec<usize>,
    pending: Vec<(usize, std::path::PathBuf, &'a Value)>,
    skipped: usize,
    layers: Value,
}

fn cached_row(file: &Path, packet: &Value) -> Option<Value> {
    let hit: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    valid(&hit["row"], packet).then_some(hit)
}

impl Batch<'_> {
    // A CPU fallback must finish this page, even if the GPU already checkpointed
    // some answers. Selecting a fresh page here could exceed the per-run limit.
    fn recover_checkpoints(&mut self) {
        self.pending.retain(|(slot, file, packet)| {
            if let Some(saved) = cached_row(file, packet) {
                self.rows[*slot] = saved["row"].clone();
                false
            } else {
                true
            }
        });
    }
}

fn assessment_path(
    dir: &Path,
    namespace: &str,
    hashes: &Value,
    packet: &Value,
) -> Result<std::path::PathBuf> {
    let doc = packet["path"].as_str().context("missing claim path")?;
    let code = packet["code_path"].as_str().unwrap_or(doc);
    let key = (
        namespace,
        hashes[doc].as_str().context("missing claim digest")?,
        hashes[code].as_str().context("missing code digest")?,
        packet,
    );
    Ok(dir.join(format!(
        "{}.json",
        runtime::hash(&serde_json::to_vec(&key)?)
    )))
}

fn select<'a>(
    dir: &Path,
    namespace: &str,
    hashes: &Value,
    packets: &'a [Value],
    selection: Selection,
    limit: usize,
    refresh: bool,
) -> Result<Batch<'a>> {
    let mut batch = Batch::default();
    let mut retry = Vec::new();
    for (i, packet) in packets.iter().enumerate() {
        let file = assessment_path(dir, namespace, hashes, packet)?;
        if !refresh && let Some(hit) = cached_row(&file, packet) {
            if selection == Selection::Page {
                batch.skipped += 1;
                continue;
            }
            batch.rows.push(hit["row"].clone());
            batch.layers = hit["layers"].clone();
        } else {
            if batch.pending.len() >= limit {
                continue;
            }
            if selection != Selection::Replay && file.with_extension("retry").exists() {
                retry.push((i, file, packet));
                continue;
            }
            batch.pending.push((batch.rows.len(), file, packet));
            batch.rows.push(Value::Null);
        }
        batch.indices.push(i);
        batch.packets.push(packet);
    }
    // Prefer unseen pairs over retrying a persistently malformed answer.
    for (i, file, packet) in retry.into_iter().take(limit - batch.pending.len()) {
        batch.indices.push(i);
        batch.packets.push(packet);
        batch.pending.push((batch.rows.len(), file, packet));
        batch.rows.push(Value::Null);
    }
    Ok(batch)
}

fn assessments(rows: &[Value], packets: &[&Value]) -> Vec<Value> {
    let mut items = Vec::new();
    for (row, packet) in rows.iter().zip(packets) {
        if let Some(line) = row["code_line"].as_str() {
            let mut item = row.clone();
            for key in ["path", "line", "end_line", "symbol", "comment"] {
                item[key] = packet[key].clone();
            }
            if packet["code_path"].is_string() {
                item["code_path"] = packet["code_path"].clone();
            }
            item["code"] = packet["code"][line].clone();
            items.push(item);
        }
    }
    items
}

impl Review<'_> {
    fn judge(&self, attempt: &Attempt<'_>, p: &mut Progress, batch: &Batch<'_>) -> Result<Value> {
        let dir = self.paths.cache.join("assessments");
        runtime::private(&dir)?;
        let (name, device) = attempt.origin();
        let needs_offload = matches!(device, "metal" | "cuda");
        let Batch {
            mut rows,
            pending,
            packets,
            indices,
            skipped: skipped_cached,
            mut layers,
        } = batch.clone();
        let with_origin = |row: &Value| {
            let mut row = row.clone();
            row["model"] = json!(name);
            row["device"] = json!(device);
            row
        };
        if !pending.is_empty() {
            let engine = match attempt {
                Attempt::Endpoint(client) => {
                    if let Err(reason) = &client.model {
                        anyhow::bail!("{reason}");
                    }
                    p.update(65, &format!("Using {name} at {}", client.base));
                    Engine::Endpoint(client)
                }
                Attempt::Managed(plan, model) => {
                    let path = model.prepare(self.paths, self.config.offline, p)?;
                    p.update(65, &format!("Loading {name} on {device}"));
                    if model.cpu {
                        Engine::Cpu(Box::new(Laya::new(&path)?))
                    } else {
                        let server = plan.server.as_deref().context("missing server")?;
                        Engine::Gpu(Box::new(Session::start(server, &path, device, p)?))
                    }
                }
            };
            let to_review = pending
                .iter()
                .map(|(_, _, packet)| *packet)
                .collect::<Vec<_>>();
            // Persist completed evidence before the next batch starts.
            let mut saved = vec![false; pending.len()];
            let result = crate::inference::judge(
                engine,
                &to_review,
                self.config.budget_seconds,
                p,
                |index, row, offload| {
                    if let Some((_, file, packet)) = pending.get(index)
                        && (!needs_offload || offload.is_some_and(gpu_confirmed))
                        && valid(row, packet)
                    {
                        saved[index] = runtime::save(
                            file,
                            &json!({"row":with_origin(row),"layers":offload})
                                .to_string()
                                .into_bytes(),
                        )
                        .is_ok();
                    }
                },
            )?;
            let answers = result["rows"].as_array().context("missing assessments")?;
            ensure!(answers.len() == pending.len(), "incomplete model response");
            layers = result["gpu_layers"].clone();
            if needs_offload {
                ensure!(
                    layers.as_str().is_some_and(gpu_confirmed),
                    "GPU offload was not confirmed"
                );
            }
            for (((i, file, packet), answer), saved) in pending.iter().zip(answers).zip(saved) {
                if answer["deferred"] == "budget" {
                    rows[*i] = json!({"deferred":"budget"});
                } else if valid(answer, packet) {
                    rows[*i] = with_origin(answer);
                    if saved {
                        continue;
                    }
                    runtime::save(
                        file,
                        &serde_json::to_vec(&json!({"row":rows[*i],"layers":layers}))?,
                    )?;
                } else {
                    runtime::save(&file.with_extension("retry"), b"")?;
                }
            }
        } else {
            p.update(90, "Reused all cached assessments");
        }
        let assessments = assessments(&rows, &packets);
        let timed_out = rows.iter().filter(|r| r["deferred"] == "budget").count();
        let rejected = rows.len() - assessments.len() - timed_out;
        let leads = assessments
            .iter()
            .filter(|v| v["label"] == "conflict")
            .count();
        Ok(
            json!({"status":if rejected+timed_out==0{"complete"}else{"partial"},"model":name,
            "budget_deferred":timed_out,"indices":indices,"skipped_cached":skipped_cached,
            "gpu_layers":layers,"reviewed":assessments.len(),
            "model_leads":leads,"rejected":rejected,"assessments":assessments}),
        )
    }
}

fn gpu_confirmed(layers: &str) -> bool {
    layers
        .split('/')
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|n| n > 0)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Verdict {
    Agrees,
    Conflict,
    Unknown,
}

#[derive(serde::Deserialize)]
struct Assessment<'a> {
    label: Verdict,
    reason: &'a str,
    code_line: &'a str,
}

fn valid(row: &Value, packet: &Value) -> bool {
    use serde::Deserialize;
    let Ok(answer) = Assessment::deserialize(row) else {
        return false;
    };
    // A rendered counterexample joins the input and both outcomes with prose.
    let limit = if matches!(answer.label, Verdict::Conflict) && row["counterexample"].is_object() {
        240
    } else {
        160
    };
    !answer.reason.trim().is_empty()
        && answer.reason.chars().count() <= limit
        && (packet["code"][answer.code_line].is_string()
            || (answer.code_line == "none" && matches!(answer.label, Verdict::Unknown)))
}

#[derive(Clone, Copy)]
pub enum Mode<'a> {
    Scan(&'a ScanOptions),
    Preview(u32),
    Assisted(&'a Config),
    Mcp(&'a Config),
}

/// Analyze one working tree or Git snapshot. Static scans rank evidence locally
/// and skip model preparation, even when a previous review populated the cache.
pub fn run(
    paths: &Paths,
    root: &Path,
    index: &IndexOptions,
    mode: Mode,
    p: &mut Progress,
    revision: Option<&Snapshot>,
) -> Result<Value> {
    ensure!(index.locale == "en", "only --locale en is available");
    let root = root.canonicalize().context("cannot open workspace root")?;
    ensure!(root.is_dir(), "expected a folder");
    p.update(2, "Checking analysis environment");
    let cache = paths.cache.join("reports");
    runtime::private(&cache)?;
    let mut name = runtime::hash(root.as_os_str().as_encoded_bytes());
    if index.tracked_only {
        name.push_str(&runtime::hash(b"tracked-only"));
    }
    if let Some(rev) = revision {
        name.push_str(&runtime::hash(&serde_json::to_vec(&rev.scope)?));
    }
    // Keep a bounded preview of ranked evidence even when inference is disabled.
    let (model, limit, options) = match mode {
        Mode::Scan(options) => (None, DEFAULT_PAIRS, Some(options)),
        Mode::Preview(preview) => (None, preview, None),
        Mode::Assisted(cfg) | Mode::Mcp(cfg) => (Some(cfg), cfg.pair_limit(), None),
    };
    let selection = match mode {
        Mode::Assisted(_) if !index.refresh => Selection::Cumulative,
        Mode::Mcp(cfg) if cfg.resume => Selection::Page,
        _ => Selection::Replay,
    };
    let resume = selection != Selection::Replay;
    let take = if resume { u32::MAX } else { limit };
    let mut snapshot = crate::inspect::scan(
        revision.map_or(&root, |rev| &rev.root),
        revision,
        &cache.join(format!("{name}.json")),
        index,
        options,
        p,
    )?;
    for key in ["packets", "ranks"] {
        snapshot[key]
            .as_array_mut()
            .context("invalid cached index")?
            .truncate(take as usize);
    }
    let mut report = snapshot["report"].take();
    report["schema"] = json!("review/1");
    report["locale"] = json!(index.locale);
    report["project"] = json!(root.file_name().unwrap_or_default().to_string_lossy());
    report["cache"] = json!({"directory":paths.cache,"models":paths.models,"index_hit":snapshot["hit"],"snapshot":snapshot["key"]});
    let all = snapshot["packets"]
        .as_array()
        .context("missing evidence pairs")?;
    let packets = all.as_slice();
    let mut analysis = json!({"status":"skipped","reviewed":0,"model_leads":0,"assessments":[],"cache_hits":0,"rejected":0});
    if model.is_none() {
        analysis["reason"] = json!("disabled");
    } else if packets.is_empty() {
        analysis["reason"] = json!("no eligible evidence pairs");
    } else if let Some(cfg) = model {
        p.update(38, "Waiting for the local inference slot");
        let _lock = paths.lock("inference.lock")?;
        p.update(40, "Checking local inference options");
        let route = models::probe(&cfg.device_options)?;
        let namespace = runtime::hash(&serde_json::to_vec(&(
            &root,
            env!("REVIEW_ID"),
            &index.locale,
            route.cache_identity(&cfg.device_options),
        ))?);
        let mut batch = select(
            &paths.cache.join("assessments"),
            &namespace,
            &snapshot["file_hashes"],
            packets,
            selection,
            limit as usize,
            index.refresh,
        )?;
        let initial_hits = batch.rows.len() - batch.pending.len();
        let review = Review { paths, config: cfg };
        let mut failures = Vec::new();
        analysis["status"] = json!("unavailable");
        let mut used = match &route {
            Route::Managed(plan) => {
                analysis["reason"] = json!(if plan.server.is_none() && plan.device != "cpu" {
                    "missing llama-server"
                } else {
                    "insufficient memory"
                });
                Some(plan)
            }
            Route::Endpoint(_) => None,
        };
        let attempts = route.attempts();
        for attempt in &attempts {
            let (name, device) = attempt.origin();
            if let Attempt::Managed(plan, _) = attempt {
                if used.is_some_and(|prev| prev.device != device) {
                    p.info(&format!("GPU unavailable, trying {name} on CPU"));
                } else {
                    p.update(
                        43,
                        &format!(
                            "{} MiB budget · preferred {name} on {device}",
                            plan.available
                        ),
                    );
                }
                used = Some(plan);
            }
            match review.judge(attempt, p, &batch) {
                Ok(a) => {
                    analysis = a;
                    break;
                }
                Err(e) => {
                    if !index.refresh {
                        batch.recover_checkpoints();
                    }
                    let message = e.to_string();
                    let short = message
                        .lines()
                        .last()
                        .unwrap_or("inference failed")
                        .chars()
                        .take(300)
                        .collect::<String>();
                    p.info(&format!("{name} on {device} unavailable · {short}"));
                    failures.push(json!({"model":name,"device":device,"error":short}));
                    analysis["reason"] = json!("model preparation or inference failed");
                }
            }
        }
        if analysis["status"] == "unavailable" && selection == Selection::Cumulative {
            let saved = assessments(&batch.rows, &batch.packets);
            if !saved.is_empty() {
                analysis["reviewed"] = json!(saved.len());
                analysis["skipped_cached"] = json!(0);
                analysis["model_leads"] =
                    json!(saved.iter().filter(|r| r["label"] == "conflict").count());
                analysis["assessments"] = json!(saved);
                analysis["indices"] = json!(batch.indices);
            }
        }
        analysis["cache_hits"] = json!(initial_hits);
        analysis["newly_reviewed"] = json!(
            analysis["reviewed"]
                .as_u64()
                .unwrap_or(0)
                .saturating_sub(initial_hits as u64)
        );
        analysis["failures"] = json!(failures);
        if let Some(plan) = used {
            analysis["device"] = json!(plan.device);
            analysis["fallback_reason"] = json!(plan.fallback_reason);
            analysis["budget_mib"] = json!(plan.available);
            analysis["host_mib"] = json!(plan.host_mib);
            analysis["gpu_free_mib"] = json!(plan.gpu_free_mib());
        } else if let Route::Endpoint(client) = &route {
            analysis["device"] = json!("endpoint");
            analysis["endpoint"] = json!(client.base);
            analysis["model"] = json!(client.model.as_ref().ok());
        }
    }
    analysis["limit"] = json!((!model.is_some_and(|cfg| cfg.all)).then_some(limit));
    analysis["budget_seconds"] = json!(model.map_or(0, |cfg| cfg.budget_seconds));
    analysis["resume"] = json!(resume);
    let indices: Vec<usize> = analysis
        .as_object_mut()
        .unwrap()
        .remove("indices")
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_else(|| (0..packets.len().min(limit as usize)).collect());
    analysis["ranking"] = indices
        .into_iter()
        .map(|i| {
            let packet = &packets[i];
            let mut rank = snapshot["ranks"][i].clone();
            rank["position"] = json!(i + 1);
            for key in ["path", "line", "symbol", "code_path"] {
                if !packet[key].is_null() {
                    rank[key] = packet[key].clone();
                }
            }
            rank
        })
        .collect();
    analysis["eligible"] = snapshot["eligible"].clone();
    let covered = analysis["reviewed"].as_u64().unwrap_or(0)
        + analysis["skipped_cached"].as_u64().unwrap_or(0);
    analysis["deferred"] = json!(snapshot["eligible"].as_u64().unwrap_or(0) - covered);
    if resume && analysis["skipped_cached"].is_number() {
        analysis["covered"] = json!(covered);
        analysis["remaining"] = analysis["deferred"].clone();
    }
    report["analysis"] = analysis;
    report["file_groups"] = crate::grouping::index(&report);
    report["engine"] = json!({"version":env!("CARGO_PKG_VERSION"),"adapter":env!("SCAN_ID")});
    let total = report["coverage"]["total_findings"].as_u64().unwrap_or(0);
    let status = if model.is_some() {
        format!(
            "{total} rule findings · evidence review {}",
            report["analysis"]["status"].as_str().unwrap()
        )
    } else {
        format!("{total} rule findings · static scan finished")
    };
    p.update(100, &status);
    Ok(report)
}

/// Write all selected snapshots in the requested format. Gate diagnostics stay
/// on stderr so callers can parse a report even when a threshold fails.
pub fn print(reports: &[Value], options: &crate::cli::ReportOptions) -> Result<()> {
    let format = options.format.unwrap_or(ReviewFormat::Markdown);
    match format {
        ReviewFormat::Markdown => crate::terminal::markdown(reports, options)?,
        ReviewFormat::Text => {
            for report in reports {
                crate::terminal::print(report)?;
            }
        }
        ReviewFormat::Json if reports.len() == 1 => {
            println!("{}", serde_json::to_string_pretty(&reports[0])?);
        }
        ReviewFormat::Json => println!("{}", serde_json::to_string_pretty(reports)?),
        ReviewFormat::Html => println!("{}", crate::render::html(reports)),
        ReviewFormat::Sarif => println!("{}", crate::render::sarif(reports)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(n: usize) -> Value {
        json!({"path":format!("f{n}.py"), "line":1, "end_line":1, "symbol":"ok",
               "comment":"Return true.", "code":{"2":"return False"}})
    }

    #[test]
    fn long_rendered_counterexamples_survive_cache_validation() {
        let mut row = json!({"label":"conflict","reason":"x".repeat(230),"code_line":"2"});
        assert!(!valid(&row, &packet(0)));
        row["counterexample"] =
            json!({"input":"1".repeat(128),"expected":"x".repeat(40),"actual":"y".repeat(40)});
        assert!(valid(&row, &packet(0)));
    }

    fn save_rows(batch: &Batch<'_>) {
        for (_, path, _) in &batch.pending {
            runtime::save(
                path,
                &serde_json::to_vec(
                    &json!({"row":{"label":"conflict","reason":"Check this.","code_line":"2"}}),
                )
                .unwrap(),
            )
            .unwrap();
        }
    }

    #[test]
    fn cumulative_pages_preserve_leads_and_stop_at_exhaustion() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let packets = (0..49).map(packet).collect::<Vec<_>>();
        let mut hashes = json!({});
        for p in &packets {
            hashes[p["path"].as_str().unwrap()] = json!("same");
        }
        let page = |limit| {
            select(
                dir.path(),
                "one",
                &hashes,
                &packets,
                Selection::Cumulative,
                limit,
                false,
            )
        };
        let first = page(24)?;
        assert_eq!(first.pending.len(), 24);
        save_rows(&first);
        let second = page(24)?;
        assert_eq!(second.pending.len(), 24);
        assert_eq!(second.indices, (0..48).collect::<Vec<_>>());
        assert_eq!(assessments(&second.rows, &second.packets).len(), 24);
        save_rows(&second);
        let last = page(24)?;
        assert_eq!(last.pending.len(), 1);
        save_rows(&last);
        let done = page(24)?;
        assert!(done.pending.is_empty());
        assert_eq!(assessments(&done.rows, &done.packets).len(), 49);
        assert_eq!(page(0)?.rows.len(), 49);
        let isolated = select(
            dir.path(),
            "two",
            &hashes,
            &packets,
            Selection::Cumulative,
            24,
            false,
        )?;
        assert_eq!(isolated.pending.len(), 24);
        assert_eq!(isolated.rows.len(), 24);
        Ok(())
    }

    #[test]
    fn fallback_continues_the_original_budget_after_checkpoints() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let packets = [packet(0), packet(1), packet(2)];
        let hashes = json!({"f0.py":"a","f1.py":"b","f2.py":"c"});
        let mut page = select(
            dir.path(),
            "test",
            &hashes,
            &packets,
            Selection::Cumulative,
            2,
            false,
        )?;
        let mut partial = page.clone();
        partial.pending.truncate(1);
        save_rows(&partial);
        page.recover_checkpoints();
        assert_eq!(page.indices, [0, 1]);
        assert_eq!(page.pending.len(), 1);
        assert_eq!(page.pending[0].0, 1);
        assert_eq!(page.rows[0]["label"], "conflict");
        Ok(())
    }

    #[test]
    fn either_file_invalidates_only_dependent_packets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut packets = [packet(0), packet(1), packet(2)];
        packets[0]["code_path"] = json!("f1.py");
        let mut hashes = json!({"f0.py":"doc","f1.py":"code","f2.py":"other"});
        let page = |hashes: &Value| {
            select(
                dir.path(),
                "one",
                hashes,
                &packets,
                Selection::Cumulative,
                3,
                false,
            )
        };
        save_rows(&page(&hashes)?);
        hashes["f0.py"] = json!("changed doc");
        assert_eq!(page(&hashes)?.pending.len(), 1);
        hashes["f0.py"] = json!("doc");
        hashes["f1.py"] = json!("changed code");
        let updated = page(&hashes)?;
        assert_eq!(updated.pending.len(), 2);
        assert_eq!(
            assessments(&updated.rows, &updated.packets)[0]["path"],
            "f2.py"
        );
        Ok(())
    }

    #[test]
    fn retry_markers_never_block_unseen_work_or_discard_cached_rows() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let packets = [packet(0), packet(1), packet(2)];
        let hashes = json!({"f0.py":"a","f1.py":"b","f2.py":"c"});
        let first = assessment_path(dir.path(), "one", &hashes, &packets[0])?;
        runtime::save(&first.with_extension("retry"), b"")?;
        let page = || {
            select(
                dir.path(),
                "one",
                &hashes,
                &packets,
                Selection::Cumulative,
                1,
                false,
            )
        };
        let next = page()?;
        assert_eq!(next.indices, vec![1]);
        save_rows(&next);
        let next = page()?;
        assert_eq!(next.indices, vec![1, 2]);
        save_rows(&next);
        let next = page()?;
        assert_eq!(next.indices, vec![1, 2, 0]);
        assert_eq!(next.pending[0].0, 2);
        Ok(())
    }
}
