use crate::{
    cli::{Backend, DeviceOptions},
    inference::endpoint::Endpoint,
    progress::Progress,
    runtime::{Paths, private, save},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

struct Asset {
    file: &'static str,
    url: &'static str,
    bytes: u64,
    sha: &'static str,
}

pub struct Model {
    pub name: &'static str,
    pub cpu: bool,
    weights: Asset,
    required_mib: u64,
}

const TOKENIZER: Asset = Asset {
    file: "laya-en-int4/tokenizer.json",
    url: "https://huggingface.co/techtheist/laya-onnx/resolve/6ca7822091b315d260f5cb7bfa82f6acc94bbffc/en/tokenizer.json",
    bytes: 3583228,
    sha: "6c8aaa9a542084f2457eab775d4eeb51f92a70c0fd9de28d5edb0ddec3c08d30",
};
const BONSAI: Model = Model {
    name: "Ternary Bonsai 2 27B",
    cpu: false,
    required_mib: 7626008928_u64.div_ceil(1 << 20) + 1792,
    weights: Asset {
        file: "Ternary-Bonsai-2-27B-Q2_0.gguf",
        url: "https://huggingface.co/prism-ml/Ternary-Bonsai-2-27B-gguf/resolve/839bd57023c1558945afea70a74fa83c054f35f9/Ternary-Bonsai-2-27B-Q2_0.gguf",
        bytes: 7626008928,
        sha: "4f99aed01b8a877e153f9aa6569a4440fe17c59701cc0953e36d7f460549e70e",
    },
};
pub const CATALOG: [Model; 2] = [
    BONSAI,
    Model {
        name: "laya-en-int4",
        cpu: true,
        required_mib: 1280,
        weights: Asset {
            file: "laya-en-int4/model.onnx",
            url: "https://huggingface.co/techtheist/laya-onnx/resolve/6ca7822091b315d260f5cb7bfa82f6acc94bbffc/en/model_int4.onnx",
            bytes: 275146608,
            sha: "91df532b0bccf9fbd75a057e0f4f820ee1c426ea0e780657a7372e695b2e4503",
        },
    },
];

impl Model {
    pub fn identity(&self) -> (&str, Option<&str>) {
        (self.weights.sha, self.cpu.then_some(TOKENIZER.sha))
    }
    pub fn prepare(
        &self,
        paths: &Paths,
        offline: bool,
        progress: &mut Progress,
    ) -> Result<PathBuf> {
        if self.cpu {
            TOKENIZER.prepare(paths, offline, progress)?;
        }
        self.weights.prepare(paths, offline, progress)
    }
    fn present(&self, paths: &Paths) -> bool {
        paths.models.join(self.weights.file).is_file()
            && (!self.cpu || paths.models.join(TOKENIZER.file).is_file())
    }
}

impl Asset {
    pub fn prepare(
        &self,
        paths: &Paths,
        offline: bool,
        progress: &mut Progress,
    ) -> Result<PathBuf> {
        private(&paths.models)?;
        let name = self.file;
        let dest = paths.models.join(name);
        private(dest.parent().unwrap())?;
        let marker = dest.with_extension("verified");
        let stamp = || -> Result<String> {
            let meta = fs::symlink_metadata(&dest)?;
            ensure!(
                meta.is_file() && meta.len() == self.bytes,
                "unexpected model size"
            );
            Ok(format!("{}:{:?}", self.sha, meta.modified()?))
        };
        if let Ok(s) = stamp()
            && fs::read_to_string(&marker).ok().as_ref() == Some(&s)
        {
            return Ok(dest);
        }
        let source = std::env::var_os("CODEPARITY_MODEL_SOURCE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".local/models"))
            .join(name);
        // Reuse an existing pinned export without requiring another project or modifying its cache.
        let source = if name.starts_with("laya-en-int4/") && !source.is_file() {
            std::env::var_os("ENGRAM_CACHE")
                .map(PathBuf::from)
                .or_else(|| dirs::home_dir().map(|p| p.join(".cache/engram")))
                .map(|p| p.join(name))
                .filter(|p| p.is_file())
                .unwrap_or(source)
        } else {
            source
        };
        let mut tmp = tempfile::NamedTempFile::new_in(&paths.models)?;
        let mut download = None;
        let existing = dest.is_file();
        let mut input: Box<dyn Read> = if existing || source.is_file() {
            progress.update(48, &format!("Verifying {name}"));
            Box::new(fs::File::open(if existing { &dest } else { &source })?)
        } else {
            ensure!(!offline, "{name} unavailable offline");
            progress.update(48, &format!("Downloading {name} from pinned revision"));
            let mut child = Command::new("curl")
                .args([
                    "-q",
                    "--fail",
                    "--location",
                    "--silent",
                    "--show-error",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--connect-timeout",
                    "20",
                    "--max-time",
                    "3600",
                ])
                .arg(self.url)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("starting curl")?;
            let stdout = child.stdout.take().unwrap();
            download = Some(child);
            Box::new(stdout)
        };
        let mut buf = vec![0; 1024 * 1024];
        let mut hasher = Sha256::new();
        let mut size = 0;
        let transfer = (|| -> Result<()> {
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                ensure!(size <= self.bytes, "oversize model file");
                hasher.update(&buf[..n]);
                if !existing {
                    tmp.write_all(&buf[..n])?;
                }
                let fraction = 100 * size / self.bytes;
                if fraction.is_multiple_of(10) {
                    progress.update(
                        49 + (fraction / 10) as u8,
                        &format!("{name} SHA-256 {fraction}%"),
                    );
                }
            }
            Ok(())
        })();
        drop(input);
        if let Some(mut child) = download {
            if transfer.is_err() {
                let _ = child.kill();
            }
            let status = child.wait()?;
            transfer?;
            ensure!(status.success(), "model download failed");
        } else {
            transfer?;
        }
        ensure!(
            size == self.bytes && format!("{:x}", hasher.finalize()) == self.sha,
            "model integrity check failed for {name}"
        );
        if !existing {
            tmp.persist(&dest)?;
        }
        save(&marker, stamp()?.as_bytes())?;
        Ok(dest)
    }
}

// Retain the accelerator estimate even when the plan switches to the CPU budget.
#[derive(Clone, Copy)]
struct GpuCheck {
    device: &'static str,
    free_mib: u64,
    budget_mib: u64,
    limited_by: &'static str,
}

#[derive(Clone)]
pub struct Plan {
    pub server: Option<PathBuf>,
    pub device: &'static str,
    pub available: u64,
    pub host_mib: u64,
    gpu: Option<GpuCheck>,
    cpu_retry: Option<u64>,
    pub fallback_reason: Option<&'static str>,
}

impl Plan {
    pub fn gpu_free_mib(&self) -> Option<u64> {
        self.gpu.map(|gpu| gpu.free_mib)
    }

    fn allowed(&self, model: &Model) -> bool {
        match self.device {
            "cpu" => model.cpu,
            "metal" | "cuda" => !model.cpu && self.server.is_some(),
            _ => false,
        }
    }

    pub fn fits(&self) -> impl Iterator<Item = &'static Model> {
        CATALOG
            .iter()
            .filter(|m| self.allowed(m) && m.required_mib <= self.available)
    }

    pub fn attempts(&self) -> impl Iterator<Item = (Plan, &'static Model)> {
        let fallback = self.cpu_retry.map(|available| Plan {
            device: "cpu",
            available,
            cpu_retry: None,
            fallback_reason: Some("GPU attempts failed"),
            ..self.clone()
        });
        std::iter::once(self.clone())
            .chain(fallback)
            .flat_map(|plan| {
                let models = plan.fits().collect::<Vec<_>>();
                models.into_iter().map(move |model| (plan.clone(), model))
            })
    }

    pub fn status(&self, paths: &Paths) -> Value {
        let gpu_check = self.gpu.map(|gpu| {
            json!({
                "device": gpu.device,
                "budget_mib": gpu.budget_mib,
                "limited_by": gpu.limited_by,
                "model": BONSAI.name,
                "present": BONSAI.present(paths),
                "required_mib": BONSAI.required_mib,
                "shortfall_mib": BONSAI.required_mib.saturating_sub(gpu.budget_mib),
            })
        });
        let runtime = match crate::inference::cpu::runtime_path() {
            Ok(path) => json!({"path":path}),
            Err(error) => json!({"error":error.to_string()}),
        };
        json!({"cache":paths.cache,"cache_retention_days":paths.retention_days,
            "models":paths.models,"server":self.server,"device":self.device,
            "host_mib":self.host_mib,"gpu_free_mib":self.gpu_free_mib(),"budget_mib":self.available,
            "gpu_check":gpu_check,
            "selected":self.fits().next().map(|m|m.name),
            "fallback_reason":self.fallback_reason,
            "cpu_model":"laya-en-int4", "onnx_runtime":runtime,
            "attempt_order":self.attempts().map(|(p,m)|json!({"device":p.device,"model":m.name})).collect::<Vec<_>>(),
            "models_by_preference":CATALOG.iter().filter(|m|self.allowed(m)).map(|m|json!({"name":m.name,"required_mib":m.required_mib,"present":m.present(paths)})).collect::<Vec<_>>()})
    }
}

struct HostMemory {
    total: u64,
    cpu: u64,
    metal: u64,
}

fn host_memory() -> HostMemory {
    if let Ok(info) = fs::read_to_string("/proc/meminfo") {
        let mib = |key: &str| {
            info.lines()
                .find(|s| s.starts_with(key))
                .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
                .unwrap_or(0)
                / 1024
        };
        let total = mib("MemTotal:");
        let mut free = mib("MemAvailable:");
        let limit = |name: &str| {
            fs::read_to_string(format!("/sys/fs/cgroup/memory.{name}"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()
        };
        if let (Some(max), Some(used)) = (limit("max"), limit("current")) {
            free = free.min(max.saturating_sub(used) >> 20);
        }
        return HostMemory {
            total,
            cpu: free.saturating_sub(1536),
            metal: 0,
        };
    }
    let total = Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(0)
        >> 20;
    let stats = Command::new("/usr/bin/vm_stat")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok());
    mac_memory(total, stats.as_deref().unwrap_or_default())
}

fn mac_memory(total: u64, stats: &str) -> HostMemory {
    let (wired, compressed) = mac_usage_bytes(stats).unwrap_or_default();
    let budget = |bytes: u64| total.saturating_sub(((bytes >> 20) + 1024).max(4096));
    // macOS can reclaim compressor space. Allow a Metal attempt while still
    // reserving wired pages and OS headroom. Keep the conservative CPU estimate.
    HostMemory {
        total,
        cpu: budget(wired + compressed),
        metal: budget(wired),
    }
}

fn mac_usage_bytes(stats: &str) -> Option<(u64, u64)> {
    let page_size = stats
        .split_once("page size of ")?
        .1
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?;
    let pages = |key: &str| {
        stats
            .lines()
            .find_map(|l| l.strip_prefix(key))?
            .trim()
            .trim_end_matches('.')
            .parse::<u64>()
            .ok()
    };
    let wired = pages("Pages wired down:")? * page_size;
    let compressed = pages("Pages occupied by compressor:").unwrap_or(0) * page_size;
    Some((wired, compressed))
}
fn devices(raw: &str) -> Vec<(&'static str, u64)> {
    raw.lines()
        .filter_map(|line| {
            let device = match line.trim().split(':').next()? {
                "MTL0" | "Metal0" => "metal",
                "CUDA0" => "cuda",
                _ => return None,
            };
            let amount = line
                .split(" MiB free")
                .next()?
                .split_whitespace()
                .last()?
                .parse()
                .ok()?;
            Some((device, amount))
        })
        .collect()
}

fn select(
    server: Option<PathBuf>,
    requested: Backend,
    cap: Option<u64>,
    host: HostMemory,
    visible: &[(&'static str, u64)],
) -> Result<Plan> {
    let cpu = host.cpu.min(cap.unwrap_or(u64::MAX));
    let mut plan = Plan {
        server,
        device: "none",
        available: 0,
        host_mib: host.total,
        gpu: None,
        cpu_retry: None,
        fallback_reason: None,
    };
    if plan.server.is_none() && requested != Backend::Cpu {
        if requested != Backend::Auto {
            return Ok(plan);
        }
        plan.fallback_reason = Some("missing llama-server");
    } else if requested != Backend::Cpu {
        let gpu = visible.iter().copied().find(|(device, _)| match requested {
            Backend::Metal => *device == "metal",
            Backend::Cuda => *device == "cuda",
            _ => true,
        });
        if let Some((device, free)) = gpu {
            plan.device = device;
            let hardware = if device == "metal" {
                free.min(host.metal)
            } else {
                free
            };
            let (budget_mib, limited_by, reason) = match cap {
                Some(limit) if limit < hardware => {
                    (limit, "--memory-mib", "GPU model exceeds --memory-mib")
                }
                _ if hardware < free => (
                    hardware,
                    "unified memory",
                    "insufficient unified memory budget for Metal",
                ),
                _ => (free, "gpu_free_mib", "insufficient GPU memory"),
            };
            plan.gpu = Some(GpuCheck {
                device,
                free_mib: free,
                budget_mib,
                limited_by,
            });
            plan.available = budget_mib;
            if requested != Backend::Auto {
                return Ok(plan);
            }
            if plan.fits().next().is_some() {
                plan.cpu_retry = Some(cpu);
                return Ok(plan);
            }
            plan.fallback_reason = Some(reason);
        } else if requested != Backend::Auto {
            bail!("requested GPU not visible to llama-server")
        } else {
            plan.fallback_reason = Some("no supported GPU");
        }
    }
    plan.device = "cpu";
    plan.available = cpu;
    Ok(plan)
}

pub enum Route {
    Managed(Plan),
    Endpoint(Endpoint),
}

pub enum Attempt<'a> {
    Managed(Plan, &'static Model),
    Endpoint(&'a Endpoint),
}

impl Attempt<'_> {
    pub fn origin(&self) -> (&str, &str) {
        match self {
            Self::Managed(plan, model) => (model.name, plan.device),
            Self::Endpoint(client) => (client.model.as_deref().unwrap_or("unknown"), "endpoint"),
        }
    }
}

impl Route {
    pub fn status(&self, paths: &Paths) -> Value {
        match self {
            Self::Managed(plan) => plan.status(paths),
            Self::Endpoint(client) => {
                let mut status = client.status();
                status["cache"] = json!(paths.cache);
                status["models"] = json!(paths.models);
                status["cache_retention_days"] = json!(paths.retention_days);
                status
            }
        }
    }

    pub fn attempts(&self) -> Vec<Attempt<'_>> {
        match self {
            Self::Managed(plan) => plan
                .attempts()
                .map(|(p, m)| Attempt::Managed(p, m))
                .collect(),
            Self::Endpoint(client) => vec![Attempt::Endpoint(client)],
        }
    }

    pub fn cache_identity(&self, cfg: &DeviceOptions) -> Value {
        match self {
            Self::Endpoint(client) => json!(["endpoint", client.base, client.model.as_ref().ok()]),
            Self::Managed(plan) => {
                let version = plan
                    .server
                    .as_ref()
                    .and_then(|p| fs::metadata(p).ok()?.modified().ok());
                json!([
                    format!("{:?}", cfg.backend()),
                    CATALOG.each_ref().map(Model::identity),
                    plan.server,
                    version
                ])
            }
        }
    }
}

pub fn probe(cfg: &DeviceOptions) -> Result<Route> {
    let device = cfg.backend();
    if device == Backend::Auto && cfg.server.is_none() && cfg.memory_mib.is_none() {
        let base = match &cfg.endpoint {
            Some(base) => Some(base.clone()),
            None => std::env::var("CODEPARITY_ENDPOINT")
                .ok()
                .map(|s| s.parse())
                .transpose()?,
        };
        let model = cfg
            .model
            .clone()
            .or_else(|| std::env::var("CODEPARITY_MODEL").ok());
        if let Some(client) = Endpoint::discover(base, model)? {
            return Ok(Route::Endpoint(client));
        }
    }
    let server = if device == Backend::Cpu {
        None
    } else if let Some(p) = &cfg.server {
        ensure!(
            p.is_absolute() && p.is_file(),
            "provide an absolute trusted llama-server location"
        );
        Some(p.canonicalize()?)
    } else {
        // Avoid running an executable from the scanned tree via a relative PATH entry.
        [
            "/Applications/Ollama.app/Contents/Resources/llama-server",
            "/opt/homebrew/bin/llama-server",
            "/usr/local/bin/llama-server",
            "/usr/bin/llama-server",
        ]
        .into_iter()
        .map(PathBuf::from)
        .chain(dirs::home_dir().map(|p| p.join(".local/bin/llama-server")))
        .find(|p| p.is_file())
    };
    let mut visible = Vec::new();
    if device != Backend::Cpu
        && let Some(s) = &server
    {
        match Command::new(s)
            .arg("--list-devices")
            .stdin(Stdio::null())
            .output()
        {
            Ok(out) if out.status.success() => {
                visible = devices(&format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            Err(e) if device != Backend::Auto => return Err(e.into()),
            _ => {}
        }
    }
    select(server, device, cfg.memory_mib, host_memory(), &visible).map(Route::Managed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(available: u64) -> HostMemory {
        HostMemory {
            total: 16384,
            cpu: available,
            metal: available,
        }
    }

    fn attempts(plan: &Plan) -> Vec<(&'static str, &'static str)> {
        plan.attempts().map(|(p, m)| (p.device, m.name)).collect()
    }

    #[test]
    fn cpu_is_laya_only_and_requires_no_server() {
        for mode in [Backend::Auto, Backend::Cpu] {
            for server in [None, Some("/server".into())] {
                let plan = |cap| select(server.clone(), mode, Some(cap), host(12000), &[]).unwrap();
                assert_eq!(attempts(&plan(1280)), [("cpu", "laya-en-int4")]);
                assert!(attempts(&plan(1279)).is_empty());
                assert_eq!(attempts(&plan(12000)), [("cpu", "laya-en-int4")]);
            }
        }
    }

    #[test]
    fn auto_prefers_only_27b_then_recalculates_cpu_budget() {
        let plan = |free, cpu| {
            select(
                Some("/server".into()),
                Backend::Auto,
                None,
                host(cpu),
                &[("cuda", free)],
            )
            .unwrap()
        };
        assert_eq!(
            attempts(&plan(12000, 5000)),
            [("cuda", BONSAI.name), ("cpu", "laya-en-int4")]
        );
        assert_eq!(attempts(&plan(12000, 1000)), [("cuda", BONSAI.name)]);
        assert_eq!(attempts(&plan(8000, 5000)), [("cpu", "laya-en-int4")]);
        assert!(attempts(&plan(8000, 500)).is_empty());
        let shared = select(
            Some("/server".into()),
            Backend::Auto,
            Some(4000),
            host(14000),
            &[("metal", 16000)],
        )
        .unwrap();
        assert_eq!(attempts(&shared), [("cpu", "laya-en-int4")]);
    }

    #[test]
    fn status_keeps_gpu_fit_after_cpu_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            cache: dir.path().join("cache"),
            retention_days: 60,
            models: dir.path().to_owned(),
        };
        fs::write(paths.models.join(BONSAI.weights.file), []).unwrap();
        let status = |mode, device, free, available, cap| {
            select(
                Some("/server".into()),
                mode,
                cap,
                host(available),
                &[(device, free)],
            )
            .unwrap()
            .status(&paths)
        };
        let auto = status(Backend::Auto, "metal", 12123, 6490, None);
        assert_eq!(auto["selected"], "laya-en-int4");
        assert_eq!(auto["gpu_free_mib"], 12123);
        assert_eq!(
            auto["gpu_check"],
            json!({
                "device":"metal", "budget_mib":6490, "limited_by":"unified memory",
                "model":"Ternary Bonsai 2 27B", "present":true, "required_mib":9065, "shortfall_mib":2575
            })
        );
        let pinned = status(Backend::Metal, "metal", 12123, 6490, Some(12000));
        assert_eq!(pinned["gpu_check"], auto["gpu_check"]);
        assert!(pinned["selected"].is_null());
        let fits = status(Backend::Auto, "metal", 12123, 9065, None);
        assert_eq!(fits["selected"], "Ternary Bonsai 2 27B");
        assert_eq!(fits["attempt_order"][0]["model"], fits["selected"]);
        assert_eq!(fits["models_by_preference"][0]["name"], fits["selected"]);
        assert_eq!(fits["gpu_check"]["shortfall_mib"], 0);
        let capped = status(Backend::Auto, "metal", 12123, 10000, Some(8000));
        assert_eq!(capped["gpu_check"]["limited_by"], "--memory-mib");
        let cuda = status(Backend::Auto, "cuda", 8000, 6490, None);
        assert_eq!(cuda["budget_mib"], 6490);
        assert_eq!(cuda["gpu_check"]["budget_mib"], 8000);
        assert_eq!(cuda["gpu_check"]["limited_by"], "gpu_free_mib");
        assert!(status(Backend::Cpu, "metal", 12123, 10000, None)["gpu_check"].is_null());
    }

    #[test]
    fn pinned_accelerators_stay_pinned() {
        let forced = |device, free| {
            select(
                Some("/server".into()),
                device,
                None,
                host(12000),
                &[("metal", free)],
            )
        };
        assert!(forced(Backend::Cuda, 12000).is_err());
        assert!(attempts(&forced(Backend::Metal, 5000).unwrap()).is_empty());
        assert_eq!(
            attempts(&forced(Backend::Metal, 12000).unwrap()),
            [("metal", BONSAI.name)]
        );
    }
    #[test]
    fn metal_can_try_bonsai_under_compression_and_retry_with_the_cpu_budget() {
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages wired down: 196608.\nPages occupied by compressor: 371072.";
        let memory = mac_memory(16384, vm);
        assert_eq!(memory.cpu, 6490);
        assert_eq!(memory.metal, 12288);
        let plan = select(
            Some("/server".into()),
            Backend::Auto,
            None,
            memory,
            &[("metal", 12123)],
        )
        .unwrap();
        assert_eq!(
            attempts(&plan),
            [("metal", BONSAI.name), ("cpu", "laya-en-int4")]
        );
        assert_eq!(plan.available, 12123);
        assert_eq!(plan.cpu_retry, Some(6490));
        assert_eq!(mac_memory(8192, vm).metal, 4096);
        assert_eq!(mac_memory(16384, "unsupported").metal, 12288);
        let wired = vm.replace("196608", "524288");
        assert_eq!(mac_memory(16384, &wired).metal, 7168);
    }
    #[test]
    fn size_ladder_and_device_detection() {
        let mut p = Plan {
            server: Some("/test".into()),
            device: "metal",
            host_mib: 16384,
            available: 12000,
            gpu: None,
            cpu_retry: None,
            fallback_reason: None,
        };
        for (budget, name) in [
            (12000, Some(BONSAI.name)),
            (5000, None),
            (3200, None),
            (1024, None),
        ] {
            p.available = budget;
            assert_eq!(p.fits().next().map(|m| m.name), name);
        }
        assert_eq!(
            devices(
                "  MTL0: Apple (12124 MiB, 12000 MiB free)\n CUDA0: Test (4000 MiB, 3000 MiB free)"
            ),
            vec![("metal", 12000), ("cuda", 3000)]
        );
    }
}
