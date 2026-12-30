//! An existing OpenAI-compatible HTTP server. Only connect to numeric loopback addresses.
use super::{ChatRequest, NamedSchema, ResponseFormat, policy, review_prompt};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{cell::Cell, net::SocketAddr, str::FromStr, time::Duration};

const PORTS: [u16; 4] = [11434, 8000, 1234, 8080];

#[derive(Clone)]
pub struct Base(String);

impl FromStr for Base {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        let raw = raw
            .strip_prefix("http://")
            .unwrap_or(raw)
            .trim_end_matches('/');
        let host = raw.strip_suffix("/v1").unwrap_or(raw);
        let addr = if let Some(port) = host.strip_prefix("localhost:") {
            SocketAddr::from((
                [127, 0, 0, 1],
                port.parse().context("invalid localhost port")?,
            ))
        } else {
            host.parse()
                .context("expected a local HTTP endpoint such as http://localhost:11434/v1")?
        };
        ensure!(
            addr.ip().is_loopback() && addr.port() != 0,
            "expected a loopback address and a nonzero port"
        );
        Ok(Self(format!("http://{addr}/v1")))
    }
}

#[derive(Clone, Copy)]
enum Format {
    Schema,
    Object,
    Plain,
}

pub struct Endpoint {
    pub base: String,
    pub model: Result<String, String>,
    models: Vec<String>,
    agent: ureq::Agent,
    key: Option<String>,
    format: Cell<Format>,
}

fn chat_model(id: &str) -> bool {
    let name = id.to_lowercase();
    !id.trim().is_empty()
        && id.len() <= 512
        && !id.chars().any(char::is_control)
        && !["embed", "rerank", "bge-", "whisper", ":cloud", "-cloud"]
            .iter()
            .any(|s| name.contains(s))
}

impl Endpoint {
    /// Auto-discovery sends no credentials or source. A pinned endpoint never falls through to another service.
    pub fn discover(base: Option<Base>, model: Option<String>) -> Result<Option<Self>> {
        if let Some(id) = &model {
            ensure!(chat_model(id), "expected a local chat model ID");
        }
        if let Some(base) = base {
            let key = std::env::var("CODEPARITY_API_KEY")
                .ok()
                .filter(|k| !k.is_empty());
            if let Some(key) = &key {
                ensure!(
                    key.bytes().all(|b| b.is_ascii_graphic()),
                    "invalid CODEPARITY_API_KEY"
                );
            }
            return Ok(Some(Self::connect(base.0, model, key, false)));
        }
        for port in PORTS {
            let mut endpoint =
                Self::connect(format!("http://127.0.0.1:{port}/v1"), None, None, true);
            if let Some(id) = &model {
                if !endpoint.models.contains(id) {
                    continue;
                }
                endpoint.model = Ok(id.clone());
            }
            if endpoint.model.is_ok() {
                return Ok(Some(endpoint));
            }
        }
        ensure!(
            model.is_none(),
            "model not found on a local server. Set --endpoint and --model"
        );
        Ok(None)
    }

    fn connect(base: String, model: Option<String>, key: Option<String>, auto: bool) -> Self {
        let mut client = Self {
            agent: ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .redirects(0)
                .timeout(Duration::from_secs(300))
                .build(),
            base,
            key,
            models: vec![],
            model: Err(String::new()),
            format: Cell::new(Format::Schema),
        };
        client.model = if let Some(model) = model {
            Ok(model)
        } else {
            client.list(auto).map_err(|e| e.to_string())
        };
        client
    }

    fn request(&self, method: &str, path: &str) -> ureq::Request {
        let request = self.agent.request(method, &format!("{}/{path}", self.base));
        match &self.key {
            Some(key) => request.set("Authorization", &format!("Bearer {key}")),
            None => request,
        }
    }

    fn list(&mut self, auto: bool) -> Result<String> {
        let timeout = if auto {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(5)
        };
        let response = self
            .request("GET", "models")
            .timeout(timeout)
            .call()
            .map_err(|e| {
                anyhow::anyhow!(
                    "Cannot list models at {} ({e}). Check the server or set --model",
                    self.base
                )
            })?;
        ensure!(response.status() == 200, "expected HTTP 200 from /models");
        let data: Value = response.into_json().context("expected JSON from /models")?;
        self.models = data["data"]
            .as_array()
            .context("expected a model list in data")?
            .iter()
            .filter_map(|m| m["id"].as_str())
            .filter(|id| chat_model(id))
            .map(str::to_owned)
            .collect();
        self.models
            .first()
            .cloned()
            .context("No local chat model listed. Load a chat model or specify --model")
    }

    pub fn status(&self) -> Value {
        let selected = self.model.as_ref().ok();
        let attempts: Vec<_> = selected
            .into_iter()
            .map(|id| json!({"device":"endpoint","model":id}))
            .collect();
        json!({"device":"endpoint","endpoint":self.base,"selected":selected,
            "listed_models":self.models,"error":self.model.as_ref().err(),"attempt_order":attempts})
    }

    pub fn classify(&self, packet: &Value) -> Result<Value> {
        let id = self.model.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
        let (prompt, evidence) = review_prompt(packet);
        let schema = policy::schema(packet);
        let schema_text = serde_json::to_string(&schema)?;
        let body = json!({
            "model":id,"stream":false,"temperature":0,"max_tokens":512,
            "messages":[{"role":"system","content":format!("{prompt}\nRespond only with one JSON object matching this schema. {schema_text}")},
                        {"role":"user","content":evidence.to_string()}]
        });
        loop {
            let response_format = match self.format.get() {
                Format::Schema => Some(ResponseFormat::JsonSchema {
                    json_schema: NamedSchema {
                        name: "assessment",
                        strict: true,
                        schema: &schema,
                    },
                }),
                Format::Object => Some(ResponseFormat::JsonObject { schema: None }),
                Format::Plain => None,
            };
            let request = ChatRequest {
                body: &body,
                response_format,
            };
            let response = match self.request("POST", "chat/completions").send_json(request) {
                Ok(r) => r,
                Err(ureq::Error::Status(400 | 422, _)) => {
                    self.format.set(match self.format.get() {
                        Format::Schema => Format::Object,
                        Format::Object => Format::Plain,
                        Format::Plain => bail!(
                            "Local server rejected the chat request. Check --model and chat support"
                        ),
                    });
                    continue;
                }
                Err(e) => bail!("Local chat request failed ({e})"),
            };
            ensure!(
                response.status() == 200,
                "expected HTTP 200 from /chat/completions"
            );
            let data: Value = response
                .into_json()
                .context("invalid chat completion response")?;
            let text = data["choices"][0]["message"]["content"]
                .as_str()
                .context("missing chat completion content")?
                .trim();
            let text = text
                .strip_prefix("```json")
                .or_else(|| text.strip_prefix("```"))
                .and_then(|s| s.strip_suffix("```"))
                .unwrap_or(text);
            let row = serde_json::from_str(text).unwrap_or(Value::Null);
            return Ok(policy::classify(&row, packet));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_only_allow_local_http() {
        for bad in [
            "https://localhost:8000/v1",
            "http://example.com:8000/v1",
            "127.0.0.1:0",
            "localhost:3000@host:8000",
            "127.0.0.1:3000/v1?token=x",
            "192.0.2.1:3000",
            "[::]:8000",
        ] {
            assert!(bad.parse::<Base>().is_err(), "{bad}");
        }
        assert_eq!(
            "localhost:11434/v1/".parse::<Base>().unwrap().0,
            "http://127.0.0.1:11434/v1"
        );
        assert_eq!(
            "http://[::1]:8000".parse::<Base>().unwrap().0,
            "http://[::1]:8000/v1"
        );
    }
}
