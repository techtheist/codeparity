//! Local model classification stays separate from static scenarios and their evidence.
use crate::{progress::Progress, ranking, scenarios::python};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{path::Path, time::Instant};
pub mod cpu;
pub mod endpoint;
mod policy;
pub mod server;

// Serialize directly to the wire so the review schema keeps its field order.
#[derive(serde::Serialize)]
struct ChatRequest<'a, S> {
    #[serde(flatten)]
    body: &'a Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat<S>>,
}

#[derive(serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ResponseFormat<S> {
    JsonObject {
        #[serde(skip_serializing_if = "Option::is_none")]
        schema: Option<S>,
    },
    JsonSchema {
        json_schema: NamedSchema<S>,
    },
}

#[derive(serde::Serialize)]
struct NamedSchema<S> {
    name: &'static str,
    strict: bool,
    schema: S,
}

fn review_prompt(p: &Value) -> (String, Value) {
    let mut prompt = include_str!("review.txt").trim().to_owned();
    let packet = policy::with_traces(p);
    if packet["static_results"].is_object() {
        prompt.push_str("\nstatic_results maps inputs to actual results traced from code. Compare each with the claim. If a listed result violates a stated promise, choose conflict and copy that input and actual result. Samples cannot prove universal agreement.");
    }
    (prompt, packet)
}

pub enum Engine<'a> {
    Cpu(Box<cpu::Laya>),
    Gpu(Box<server::Session>),
    Endpoint(&'a endpoint::Endpoint),
}

impl Engine<'_> {
    fn layers(&self) -> Option<String> {
        if let Self::Gpu(s) = self {
            s.layers()
        } else {
            None
        }
    }
}

pub fn judge(
    mut engine: Engine<'_>,
    packets: &[&Value],
    budget: u32,
    p: &mut Progress,
    mut checkpoint: impl FnMut(usize, &Value, Option<&str>),
) -> Result<Value> {
    let start = Instant::now();
    let mut rows = Vec::new();
    while rows.len() < packets.len() && (budget == 0 || start.elapsed().as_secs() < budget.into()) {
        let n = rows.len();
        let batch = match &mut engine {
            Engine::Cpu(cpu) => vec![cpu.assess(packets[n])?],
            Engine::Endpoint(client) => vec![client.classify(packets[n])?],
            Engine::Gpu(session) => {
                let session = session.as_ref();
                let first = || session.classify(packets[n]);
                if n == 0 || n + 1 == packets.len() {
                    vec![first()?]
                } else {
                    std::thread::scope(|scope| -> Result<Vec<Value>> {
                        let other = scope.spawn(|| session.classify(packets[n + 1]));
                        Ok(vec![
                            first()?,
                            other
                                .join()
                                .map_err(|_| anyhow::anyhow!("local inference failed"))??,
                        ])
                    })?
                }
            }
        };
        for row in batch {
            checkpoint(rows.len(), &row, engine.layers().as_deref());
            rows.push(row);
            p.update(
                (73 + 21 * rows.len() / packets.len()) as u8,
                &format!("Reviewed {}/{} evidence pairs", rows.len(), packets.len()),
            );
        }
    }
    rows.resize(packets.len(), json!({"deferred":"budget"}));
    Ok(json!({"rows":rows,"gpu_layers":engine.layers()}))
}
