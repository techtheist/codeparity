//! Experimental local evidence retrieval. Recommendations and syntactic witnesses remain unverified.
use anyhow::{Result, ensure};
use codeparity::{
    re,
    scenarios::{
        self, ASSERT, Audit, BEHAVIOR, EFFECT, EXIT, FAMILIES, GUARD, Repo, SETUP, nodes, row, text,
    },
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};
use tree_sitter::Node;
mod extract;
pub(crate) use extract::span;
mod index;
mod map;
mod python;
mod rank;
mod review;
#[derive(Default)]
struct Method {
    file: String,
    line: usize,
    name: String,
    owner: String,
    first: usize,
    body: String,
    clean: String,
    desc: String,
    calls: BTreeSet<String>,
    syntax_calls: BTreeSet<String>,
    returns: Vec<Value>,
    observations: Vec<Value>,
    checks: BTreeMap<String, BTreeSet<usize>>,
    helpers: BTreeMap<String, Vec<Value>>,
    comments: Vec<Value>,
    docs: Vec<Value>,
    literals: BTreeMap<String, usize>,
    asserted: BTreeMap<String, usize>,
    ignored: bool,
}

impl Method {
    fn site(&self) -> Value {
        json!({"file":self.file,"line":self.line,"name":self.name})
    }
    fn typed<'a>(&'a self, test: &'a Method) -> impl Iterator<Item = &'a Value> {
        test.observations.iter().filter(|o| {
            !self.owner.is_empty() && o["owner"] == self.owner && o["name"] == self.name
        })
    }
}

#[derive(Default)]
struct Inventory {
    code: Vec<Method>,
    tests: Vec<Method>,
    docs: Vec<Value>,
    skipped: Vec<Value>,
    files: BTreeMap<&'static str, Vec<String>>,
    commands: Vec<(String, std::path::PathBuf, String, usize)>,
}

impl Inventory {
    fn coverage(&self) -> Value {
        let counts = self
            .files
            .iter()
            .map(|(k, v)| (*k, v.len()))
            .collect::<BTreeMap<_, _>>();
        json!({"files":counts,"methods":{"test":self.tests.len(),"code":self.code.len()},"verified":0})
    }
    fn push(&mut self, m: Method, test: bool) {
        if test {
            self.tests.push(m);
        } else {
            self.code.push(m);
        }
    }
}

fn limit(r: &Value) -> usize {
    r["limit"].as_u64().map_or(usize::MAX, |v| v as usize)
}

fn count<'a>(items: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, usize> {
    let mut map = BTreeMap::new();
    for key in items {
        *map.entry(key).or_default() += 1;
    }
    map
}

pub fn run(request: &Value) -> Result<Value> {
    ensure!(request["protocol"] == 1, "unsupported protocol");
    let root = Path::new(request["root"].as_str().unwrap_or_default()).canonicalize()?;
    let mut audit = Audit::default();
    let mut repo = Repo::discover(&root, false, &mut audit);
    // Experimental retrieval uses Git's tracked and non-ignored files. Plain audits
    // retain their independent working-tree discovery rules.
    if root.join(".git").exists() {
        let visible = crate::revisions::visible_paths(&root)?;
        repo.files.retain(|path, _| visible.contains(path));
        repo.trees.retain(|path, _| visible.contains(path));
        audit.errors.retain(|e| {
            e["path"]
                .as_str()
                .is_some_and(|p| visible.contains(Path::new(p)))
        });
    }
    let code_first = request["code_first"] == true;
    let mut inventory = index::build(&repo, request, code_first, &audit);
    let device = request["embedding_device"].as_str().unwrap_or("cpu");
    if code_first {
        return map::build(&repo, &inventory, request, device);
    }
    let mode = request["extractor"].as_str().unwrap_or("rules");
    ensure!(
        matches!(mode, "rules" | "clauses" | "both" | "gliner"),
        "unknown extractor"
    );
    let mut claims = std::mem::take(&mut inventory.docs);
    let total = claims.len();
    claims.truncate(limit(request));
    let raw = if !claims.is_empty() && matches!(mode, "both" | "gliner") {
        let rows = crate::embedding::learned(
            &claims
                .iter()
                .map(|q| q["text"].as_str().unwrap())
                .collect::<Vec<_>>(),
        )?;
        ensure!(
            rows.len() == claims.len(),
            "wrong number of learned extraction results"
        );
        rows
    } else {
        vec![vec![]; claims.len()]
    };
    let hits = rank::rank(&inventory, &claims, device)?;
    let mut review = vec![];
    let mut proposals = BTreeMap::new();
    let unique = count(
        inventory
            .code
            .iter()
            .filter(|m| m.file.ends_with(".py"))
            .map(|m| m.name.as_str()),
    );
    let mut lines = HashMap::new();
    for (i, (q, mut hits)) in claims.iter_mut().zip(hits).enumerate() {
        let src = &repo.files[Path::new(q["file"].as_str().unwrap())];
        let rows = lines
            .entry(q["file"].as_str().unwrap().to_owned())
            .or_insert_with(|| src.lines().collect::<Vec<_>>());
        let first = q["lines"][0].as_u64().unwrap() as usize;
        let end = q["lines"][1].as_u64().unwrap() as usize;
        q["source_lines"] = json!(rows.get(first - 1..end).unwrap_or_default());
        let mut parts = match mode {
            "gliner" => vec![],
            _ => extract::proposals(
                q["text"].as_str().unwrap(),
                if mode == "clauses" {
                    "clauses"
                } else {
                    "rules"
                },
            ),
        };
        if !raw[i].is_empty() {
            q["gliner_candidates"] = json!(raw[i].len());
            let score = |v: &Value| {
                let [a, b] =
                    ["condition", "outcome"].map(|k| v[k]["confidence"].as_f64().unwrap_or(0.));
                (a.min(b), a + b)
            };
            let mut best = &raw[i][0];
            for v in &raw[i][1..] {
                if score(v) > score(best) {
                    best = v;
                }
            }
            let mut v = best.clone();
            let (a, b) = (&v["condition"], &v["outcome"]);
            v["overlap"] = json!(
                !a.is_null()
                    && !b.is_null()
                    && a["start"].as_u64() < b["end"].as_u64()
                    && b["start"].as_u64() < a["end"].as_u64()
            );
            parts.push(v);
        }
        for p in &parts {
            *proposals
                .entry(p["source"].as_str().unwrap_or("gliner").to_owned())
                .or_insert(0usize) += 1;
        }
        hits.prioritize(q, &inventory, &unique);
        hits.attach(q, &mut parts);
        q["proposals"] = Value::Array(parts);
        if let Some(mut trace) = review::packet(q, &hits, &unique) {
            trace["claim_index"] = json!(i);
            review.push(trace);
        }
    }
    let mut coverage = inventory.coverage();
    coverage["candidates"] = json!(total);
    coverage["processed"] = json!(claims.len());
    coverage["deferred"] = json!(total - claims.len());
    coverage["review_items"] = json!(review.len());
    coverage["proposals"] = json!(proposals);
    coverage["unchecked"] = json!(claims.len());
    Ok(json!({
        "protocol": 1,
        "plugin": "behavior",
        "embedding_device_requested": device,
        "complete": claims.len()==total&&inventory.skipped.is_empty(),
        "skipped": inventory.skipped,
        "claims": claims,
        "review": review,
        "errors": [],
        "findings": [],
        "coverage": coverage
    }))
}
