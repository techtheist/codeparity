//! MiniLM retrieval for experimental scans. Keep embeddings and model suggestions out of audit findings.
use anyhow::{Context, Result, ensure};
use ort::{
    ep::coreml::{ComputeUnits, CoreML, ModelFormat},
    session::{Session, builder::GraphOptimizationLevel},
    value::Tensor,
};
use serde_json::Value;
use std::process::{Command, Stdio};
use tokenizers::{PaddingParams, Tokenizer, TruncationParams};

/// Sort by length before padding. Return rows in the caller's order, with padding excluded
/// from the mean. The exported graph produces one hidden vector per token.
pub fn encode(texts: &[String], device: &str) -> Result<Vec<Vec<f64>>> {
    if texts.is_empty() {
        return Ok(vec![]);
    }
    crate::inference::cpu::initialize()?;
    let dir = crate::runtime::checkout()
        .context("experimental extraction requires a local CodeParity checkout")?
        .join(".local/models/all-MiniLM-L6-v2");
    let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json"))
        .map_err(anyhow::Error::msg)
        .context("MiniLM tokenizer unavailable, see eval/behavior/README.md")?;
    tokenizer
        .with_truncation(Some(TruncationParams {
            max_length: 96,
            ..Default::default()
        }))
        .map_err(anyhow::Error::msg)?
        .with_padding(Some(PaddingParams::default()));
    let mut builder = Session::builder()?
        .with_intra_threads(4)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let model = match device {
        "cpu" => "model.onnx",
        "coreml" => {
            let provider = CoreML::default()
                .with_model_format(ModelFormat::MLProgram)
                .with_compute_units(ComputeUnits::CPUAndGPU)
                .build()
                .error_on_failure();
            builder = builder
                .with_optimization_level(GraphOptimizationLevel::Level1)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .with_execution_providers([provider])
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            "model-fp32.onnx"
        }
        _ => anyhow::bail!("unknown embedding device"),
    };
    let mut session = builder.commit_from_file(dir.join(model))?;
    let mut result = vec![Vec::new(); texts.len()];
    let mut order: Vec<_> = (0..texts.len()).collect();
    order.sort_by_key(|&i| texts[i].len());
    for batch in order.chunks(32) {
        let encoded = tokenizer
            .encode_batch(
                batch.iter().map(|&i| texts[i].as_str()).collect::<Vec<_>>(),
                true,
            )
            .map_err(anyhow::Error::msg)?;
        let shape = [batch.len(), encoded[0].len()];
        let ids: Vec<_> = encoded
            .iter()
            .flat_map(|e| e.get_ids().iter().copied().map(i64::from))
            .collect();
        let mask: Vec<_> = encoded
            .iter()
            .flat_map(|e| e.get_attention_mask().iter().copied().map(i64::from))
            .collect();
        let outputs = session.run(ort::inputs![
        "token_type_ids"=>Tensor::from_array((shape,vec![0i64;ids.len()]))?,
        "input_ids"=>Tensor::from_array((shape,ids))?,
        "attention_mask"=>Tensor::from_array((shape,mask))?
        ])?;
        let (dims, hidden) = outputs[0].try_extract_tensor::<f32>()?;
        ensure!(
            dims.len() == 3
                && dims[0] == shape[0] as i64
                && dims[1] == shape[1] as i64
                && dims[2] > 0,
            "expected token embeddings"
        );
        let width = dims[2] as usize;
        for ((tokens, encoding), &idx) in hidden
            .chunks_exact(shape[1] * width)
            .zip(encoded)
            .zip(batch)
        {
            let mut sum = vec![0.; width];
            for (token, &enabled) in tokens
                .chunks_exact(width)
                .zip(encoding.get_attention_mask())
            {
                if enabled != 0 {
                    for (s, x) in sum.iter_mut().zip(token) {
                        *s += f64::from(*x);
                    }
                }
            }
            let norm = sum.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-9);
            for x in &mut sum {
                *x /= norm;
            }
            result[idx] = sum;
        }
    }
    Ok(result)
}

/// The opt-in GLiNER experiment accepts sentences only. Its process never receives a target path.
pub fn learned(texts: &[&str]) -> Result<Vec<Vec<Value>>> {
    if texts.is_empty() {
        return Ok(vec![]);
    }
    let tool = crate::runtime::checkout()
        .context("experimental extraction requires a local CodeParity checkout")?
        .join("eval/gliner/propose");
    let mut child = Command::new(tool)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("GLiNER experiment unavailable, see eval/behavior/README.md")?;
    let sent = serde_json::to_writer(child.stdin.take().unwrap(), texts);
    let out = child.wait_with_output()?;
    ensure!(out.status.success(), "GLiNER experiment failed");
    sent?;
    let groups: Vec<Vec<Value>> = serde_json::from_slice(&out.stdout)?;
    ensure!(groups.len() == texts.len(), "incomplete GLiNER response");
    Ok(groups)
}
