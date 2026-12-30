//! Authenticated loopback-only llama-server. Its startup timeout is separate from the review budget.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
pub struct Session {
    child: Child,
    _private: tempfile::TempDir,
    offload: Arc<Mutex<Option<String>>>,
    agent: ureq::Agent,
    url: String,
    token: String,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Session {
    pub fn start(server: &Path, model: &Path, device: &str, p: &mut Progress) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("{e}"))?;
        let token = crate::runtime::hash(&secret);
        let private = tempfile::tempdir()?;
        let key = private.path().join("key");
        std::fs::write(&key, &token)?;
        let mut cmd = Command::new(server.canonicalize()?);
        cmd.args([
            "--offline",
            "--no-ui",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--api-key-file",
        ])
        .arg(key)
        .arg("-m")
        .arg(model.canonicalize()?)
        .args([
            "-np",
            "2",
            "-c",
            "8192",
            "--reasoning",
            "off",
            "--reasoning-budget",
            "0",
            "-lv",
            "4",
            "--ctx-checkpoints",
            "2",
            "--cache-ram",
            "0",
        ]);
        let dev = match device {
            "cuda" => "CUDA0",
            "metal" => "MTL0",
            "cpu" => "none",
            "auto" => "",
            _ => anyhow::bail!("unsupported device"),
        };
        if !dev.is_empty() {
            cmd.args([
                "--device",
                dev,
                "--gpu-layers",
                if dev == "none" { "0" } else { "all" },
            ]);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let offload = Arc::new(Mutex::new(None));
        let layers = offload.clone();
        let log = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(log).lines().map_while(Result::ok) {
                if let Some(count) = line
                    .split("offloaded ")
                    .nth(1)
                    .and_then(|s| s.split_whitespace().next())
                {
                    *layers.lock().unwrap() = Some(count.to_string());
                }
            }
        });
        let mut session = Self {
            child,
            _private: private,
            offload,
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout(Duration::from_secs(300))
                .build(),
            url: format!("http://127.0.0.1:{port}"),
            token,
        };
        let start = Instant::now();
        let mut notice = 5;
        loop {
            ensure!(
                session.child.try_wait()?.is_none(),
                "local inference process exited during startup"
            );
            let t = start.elapsed().as_secs();
            ensure!(t < 300, "local model readiness timed out");
            let reply = session
                .agent
                .get(&format!("{}/health", session.url))
                .set("Authorization", &format!("Bearer {}", session.token))
                .timeout(Duration::from_secs(2))
                .call();
            if let Ok(response) = reply
                && response
                    .into_json::<Value>()
                    .is_ok_and(|v| v["status"] == "ok")
            {
                break;
            }
            if t >= notice {
                p.update(
                    66,
                    &format!("Waiting for local model readiness ({t}s elapsed)"),
                );
                notice += 15;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        p.update(72, "Local model ready");
        Ok(session)
    }
    pub fn layers(&self) -> Option<String> {
        self.offload.lock().ok()?.clone()
    }
    pub fn request(
        &self,
        prompt: &str,
        text: &str,
        schema: impl serde::Serialize,
        max_tokens: usize,
    ) -> Result<Value> {
        let body = json!({
            "messages":[{"role":"system","content":prompt},{"role":"user","content":text}],
            "chat_template_kwargs":{"enable_thinking":false},
            "seed":1,"temperature":0,"max_tokens":max_tokens
        });
        let response: Value = self
            .agent
            .post(&format!("{}/v1/chat/completions", self.url))
            .set("Authorization", &format!("Bearer {}", self.token))
            .send_json(ChatRequest {
                body: &body,
                response_format: Some(ResponseFormat::JsonObject {
                    schema: Some(schema),
                }),
            })?
            .into_json()?;
        Ok(serde_json::from_str(
            response["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or(""),
        )
        .unwrap_or(Value::Null))
    }
    pub fn classify(&self, p: &Value) -> Result<Value> {
        let (prompt, packet) = review_prompt(p);
        let row = self.request(&prompt, &packet.to_string(), policy::schema(p), 256)?;
        Ok(policy::classify(&row, p))
    }
}
