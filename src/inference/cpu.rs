//! Laya compares both permutations. A result must clear the threshold in each one.
use super::*;
use codeparity::re;
use ort::{session::Session, value::Tensor};
use std::sync::OnceLock;
use tokenizers::Tokenizer;

/// Locate the CPU runtime without loading native code during a device check.
pub fn runtime_path() -> Result<std::path::PathBuf> {
    if let Some(explicit) = std::env::var_os("ORT_DYLIB_PATH") {
        let path = std::path::PathBuf::from(explicit);
        ensure!(path.is_absolute(), "ORT_DYLIB_PATH must be absolute");
        ensure!(
            path.is_file(),
            "ORT_DYLIB_PATH must point to an ONNX Runtime library file"
        );
        return Ok(path);
    }
    let library = format!(
        "{}onnxruntime{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    let local = crate::runtime::checkout().map(|root| root.join(".local/lib"));
    local
        .as_deref()
        .into_iter()
        .chain([
            Path::new("/opt/homebrew/lib"),
            Path::new("/usr/local/lib"),
            Path::new("/usr/lib"),
            Path::new("/usr/lib/x86_64-linux-gnu"),
            Path::new("/usr/lib/aarch64-linux-gnu"),
        ])
        .map(|d| d.join(&library))
        .find(|p| p.is_file())
        .context("ONNX Runtime not found. Set ORT_DYLIB_PATH to its absolute library path")
}

pub fn initialize() -> Result<()> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        let path = runtime_path().map_err(|e| e.to_string())?;
        ort::init_from(path)
            .map_err(|e| e.to_string())?
            .with_telemetry(false)
            .commit();
        Ok(())
    })
    .clone()
    .map_err(anyhow::Error::msg)
}
pub struct Laya {
    session: Session,
    tokenizer: Tokenizer,
    cls: i64,
    sep: i64,
    mask: i64,
}
impl Laya {
    pub fn new(model: &Path) -> Result<Self> {
        initialize()?;
        let mut tokenizer = Tokenizer::from_file(model.with_file_name("tokenizer.json"))
            .map_err(anyhow::Error::msg)?;
        tokenizer
            .with_truncation(None)
            .map_err(anyhow::Error::msg)?
            .with_padding(None);
        let token = |name| {
            tokenizer
                .token_to_id(name)
                .map(i64::from)
                .context("missing marker")
        };
        let session = Session::builder()?
            .with_intra_threads(4)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_inter_threads(1)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .commit_from_file(model)?;
        Ok(Self {
            session,
            cls: token("[CLS]")?,
            sep: token("[SEP]")?,
            mask: token("[MASK]")?,
            tokenizer,
        })
    }
    fn encode(&self, s: &str) -> Result<Vec<i64>> {
        Ok(self
            .tokenizer
            .encode(s.replace("[MASK]", " "), false)
            .map_err(anyhow::Error::msg)?
            .get_ids()
            .iter()
            .copied()
            .map(i64::from)
            .collect())
    }
    fn decide(&mut self, premise: &str, claim: &str) -> Result<&'static str> {
        let mut head = vec![self.cls];
        head.extend(self.encode(
            "choice question: What is the relationship between `premise` and `hypothesis`?",
        )?);
        head.push(self.sep);
        let body = self.encode(&format!(
            "{{\"premise\": {}, \"hypothesis\": {}}}",
            json!(premise),
            json!(claim)
        ))?;
        let options = [
            " entailment: the premise implies the hypothesis is true",
            " neutral: the premise neither implies nor contradicts the hypothesis",
            " contradiction: the premise implies the hypothesis is false",
        ];
        let mut ids = vec![];
        let mut pos = vec![];
        for order in [[0, 1, 2], [2, 1, 0]] {
            let mut seq = head.clone();
            for i in order {
                pos.push(seq.len() as i64);
                seq.push(self.mask);
                seq.extend(self.encode(options[i])?);
            }
            seq.push(self.sep);
            seq.extend_from_slice(&body);
            seq.push(self.sep);
            if seq.len() > 512 {
                return Ok("unknown");
            }
            ids.extend(seq);
        }
        let shape = [2, ids.len() / 2];
        let results = self.session.run(ort::inputs![
 "attention_mask"=>Tensor::from_array((shape,vec![1i64;ids.len()]))?,
 "input_ids"=>Tensor::from_array((shape,ids))?,
 "marker_pos"=>Tensor::from_array(([2,3],pos))?,
 "marker_mask"=>Tensor::from_array(([2,3],vec![true;6]))?,
 "qtype"=>Tensor::from_array(([2],vec![0i64;2]))?])?;
        let (_, logits) = results
            .get("logits")
            .context("missing logits")?
            .try_extract_tensor::<f32>()?;
        Ok(consensus(logits))
    }
    pub fn assess(&mut self, p: &Value) -> Result<Value> {
        if let Some((line, code)) = citation(p) {
            let label = self.decide(&code, p["comment"].as_str().unwrap_or_default())?;
            if label != "unknown" {
                let result = if label == "conflict" {
                    "contradicts"
                } else {
                    "supports"
                };
                return Ok(policy::validate(
                    &json!({"code_line":line,"label":label,"reason":format!("Both Laya answer orders indicate the snippet {result} the claim. Check the cited statement.")}),
                    p,
                ));
            }
        }
        Ok(
            json!({"code_line":"none","label":"unknown","reason":"No stable classification with a single citable statement."}),
        )
    }
}
fn consensus(logits: &[f32]) -> &'static str {
    if logits.len() != 6 {
        return "unknown";
    }
    let stable = |a: &[f32], i: usize| {
        a.iter()
            .map(|x| ((f64::from(*x) - f64::from(a[i])) / 1.7601518630981445).exp())
            .sum::<f64>()
            <= 1.25
    };
    for (i, label) in ["agrees", "unknown", "conflict"].into_iter().enumerate() {
        if stable(&logits[..3], i) && stable(&logits[3..], 2 - i) {
            return label;
        }
    }
    "unknown"
}
fn citation(p: &Value) -> Option<(String, String)> {
    let mut lines = ranking::numbered_lines(&p["context"]);
    lines.extend(ranking::numbered_lines(&p["code"]));
    lines.sort_unstable();
    let n = if lines.len() == 1 {
        lines[0].0
    } else {
        let mut exits = lines
            .iter()
            .filter(|(_, s)| re!(r"^\s*(?:return|throw|raise)\b").is_match(s));
        let n = exits.next()?.0;
        if exits.next().is_some() {
            return None;
        }
        n
    }
    .to_string();
    p["code"].get(&n)?;
    Some((
        n,
        lines
            .into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_agreement_and_single_target() {
        assert_eq!(consensus(&[10., 0., 0., 0., 0., 10.]), "agrees");
        assert_eq!(consensus(&[10., 0., 0., 10., 0., 0.]), "unknown");
        assert!(citation(&json!({"context":{"1":"return False"},"code":{"3":"x = 1"}})).is_none());
        assert!(citation(&json!({"code":{"3":"return True","5":"return False"}})).is_none());
    }
}
