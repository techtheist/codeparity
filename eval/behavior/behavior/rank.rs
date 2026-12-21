//! Rank documentation against candidate methods by lexical and embedding similarity, then add one-hop call hints.
use super::*;
pub(super) fn plain(s: &str) -> String {
    let expanded = re!(r"([a-z])([A-Z])").replace_all(s, "$1 $2");
    re!(r"[a-zA-Z]{2,}")
        .find_iter(&expanded)
        .map(|x| x.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

const STOP: &str = "for this that with into from after before and are the its let self pub does can only when them then some use you has not any but all new there where will none true false fn first one file void public private static impl final async string result test tests java rust src return crate unwrap assert";
fn tokens(s: &str) -> BTreeSet<String> {
    static STOPWORDS: std::sync::LazyLock<HashSet<&str>> =
        std::sync::LazyLock::new(|| STOP.split_whitespace().collect());
    plain(s)
        .split_whitespace()
        .filter(|t| !STOPWORDS.contains(t))
        .map(str::to_owned)
        .collect()
}

fn related(terms: &BTreeSet<String>) -> BTreeSet<String> {
    FAMILIES
        .iter()
        .filter(|family| family.split_whitespace().any(|t| terms.contains(t)))
        .flat_map(|f| f.split_whitespace())
        .filter(|t| !terms.contains(*t))
        .map(str::to_owned)
        .collect()
}

pub(super) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn rescale(scores: &mut [f64]) {
    let min = scores.iter().copied().fold(f64::INFINITY, f64::min);
    let width = (scores.iter().copied().fold(f64::NEG_INFINITY, f64::max) - min).max(1e-9);
    for x in scores {
        *x = (*x - min) / width;
    }
}

struct Pool<'a> {
    methods: &'a [Method],
    vectors: Vec<Vec<f64>>,
    frequencies: HashMap<&'a str, Vec<(usize, f64)>>,
    lengths: Vec<f64>,
}
impl<'a> Pool<'a> {
    fn new(methods: &'a [Method], device: &str) -> Result<Self> {
        let mut frequencies = HashMap::<_, Vec<_>>::new();
        let mut lengths = vec![];
        for (i, m) in methods.iter().enumerate() {
            let words = count(m.desc.split_whitespace());
            lengths.push(words.values().sum::<usize>() as f64);
            for (word, n) in words {
                frequencies.entry(word).or_default().push((i, n as f64));
            }
        }
        let avg = lengths.iter().sum::<f64>() / (methods.len().max(1) as f64);
        for v in &mut lengths {
            *v = 1.2 * (0.25 + 0.75 * *v / avg.max(1e-9));
        }
        let vectors = if methods.is_empty() {
            vec![]
        } else {
            crate::embedding::encode(
                &methods.iter().map(|m| m.desc.clone()).collect::<Vec<_>>(),
                device,
            )?
        };
        Ok(Self {
            methods,
            vectors,
            frequencies,
            lengths,
        })
    }
    fn score(&self, q: &str, vector: &[f64]) -> Vec<f64> {
        let mut dense = self
            .vectors
            .iter()
            .map(|v| dot(v, vector))
            .collect::<Vec<_>>();
        let mut scores = vec![0.; self.methods.len()];
        let words = tokens(q);
        let aliases = tokens(&related(&words).into_iter().collect::<Vec<_>>().join(" "));
        for (terms, weight) in [(words, 1.), (aliases, 0.25)] {
            for word in terms {
                if let Some(entries) = self.frequencies.get(word.as_str()) {
                    let idf =
                        ((self.methods.len() as f64 + 1.) / (entries.len() as f64 + 0.5)).ln();
                    for &(i, n) in entries {
                        scores[i] += idf * n * 2.2 / (n + self.lengths[i]) * weight;
                    }
                }
            }
        }
        rescale(&mut dense);
        rescale(&mut scores);
        for (v, d) in scores.iter_mut().zip(dense) {
            *v = (*v + d) / 2.;
        }
        scores
    }
}

fn top(scores: &[f64]) -> Vec<usize> {
    let mut order = (0..scores.len()).collect::<Vec<_>>();
    order.sort_by(|&x, &y| scores[y].total_cmp(&scores[x]));
    order.truncate(3);
    order
}

pub(super) struct Hits<'a> {
    pub code: Vec<&'a Method>,
    pub tests: Vec<&'a Method>,
}

pub(super) fn rank<'a>(
    index: &'a Inventory,
    queries: &[Value],
    device: &str,
) -> Result<Vec<Hits<'a>>> {
    if queries.is_empty() || index.code.is_empty() && index.tests.is_empty() {
        return Ok(queries
            .iter()
            .map(|_| Hits {
                code: vec![],
                tests: vec![],
            })
            .collect());
    }
    let texts = queries
        .iter()
        .map(|q| plain(q["text"].as_str().unwrap()))
        .collect::<Vec<_>>();
    let vectors = crate::embedding::encode(&texts, device)?;
    let code = Pool::new(&index.code, device)?;
    let tests = Pool::new(&index.tests, device)?;
    let names = count(index.code.iter().map(|m| m.name.as_str()));
    let callers = count(
        index
            .code
            .iter()
            .flat_map(|m| m.calls.iter().map(String::as_str)),
    );
    let mut out = vec![];
    for (q, vector) in texts.iter().zip(vectors) {
        let mut cs = code.score(q, &vector);
        let ts = tests.score(q, &vector);
        if !cs.is_empty() && !ts.is_empty() {
            rescale(&mut cs);
            let mut bonus = vec![0f64; cs.len()];
            for (test, scores, pool) in [(true, &ts, &index.tests), (false, &cs, &index.code)] {
                for (rank, i) in top(scores).into_iter().enumerate() {
                    let seed = &pool[i];
                    for (j, m) in index.code.iter().enumerate() {
                        if !test && j == i {
                            continue;
                        }
                        let weight = |key: &str, reverse: bool| {
                            let calls = callers.get(key).copied().unwrap_or(1) as f64;
                            1. / ((rank + 1) as f64
                                * names[key] as f64
                                * if reverse { calls } else { calls.sqrt() })
                        };
                        if seed.calls.contains(&m.name) {
                            bonus[j] += weight(&m.name, false);
                        }
                        if !test && m.calls.contains(&seed.name) {
                            bonus[j] += weight(&seed.name, true);
                        }
                    }
                }
            }
            for (s, b) in cs.iter_mut().zip(bonus) {
                *s += 0.4 * b.min(1.);
            }
        }
        out.push(Hits {
            code: top(&cs)
                .into_iter()
                .filter(|&i| cs[i] > 0.)
                .map(|i| &index.code[i])
                .collect(),
            tests: top(&ts)
                .into_iter()
                .filter(|&i| ts[i] > 0.)
                .map(|i| &index.tests[i])
                .collect(),
        });
    }
    Ok(out)
}
impl<'a> Hits<'a> {
    pub fn prioritize(&mut self, q: &Value, index: &'a Inventory, unique: &BTreeMap<&str, usize>) {
        if let Some(m) = index
            .code
            .iter()
            .find(|m| q["owner_line"] == m.line && q["file"] == m.file)
        {
            self.code.retain(|v| !std::ptr::eq(*v, m));
            self.code.insert(0, m);
            self.code.truncate(3);
            self.tests.sort_by_key(|t| m.typed(t).next().is_none());
            let direct = index
                .tests
                .iter()
                .filter(|t| m.typed(t).next().is_some())
                .collect::<Vec<_>>();
            let position = self
                .tests
                .iter()
                .take_while(|t| m.typed(t).next().is_some())
                .count();
            self.tests.splice(position..position, direct);
        }
        if let Some(m) = self
            .code
            .first()
            .filter(|m| m.file.ends_with(".py") && unique.get(m.name.as_str()) == Some(&1))
        {
            self.tests.extend(
                index
                    .tests
                    .iter()
                    .filter(|t| t.checks.contains_key(&m.name)),
            );
        }
        let mut seen = HashSet::new();
        self.tests.retain(|m| seen.insert(std::ptr::from_ref(*m)));
        self.tests.truncate(3);
    }
    pub fn attach(&self, q: &mut Value, parts: &mut [Value]) {
        let names = self.code.iter().map(|m| m.name.as_str()).collect();
        for (kind, methods) in [("code", &self.code), ("test", &self.tests)] {
            q["methods"][kind] = json!(methods.iter().map(|m| m.site()).collect::<Vec<_>>());
            for p in parts.iter_mut() {
                let evidence=methods.iter().map(|m|json!({"condition":sites(m,kind,true,&p["condition"],&names),"outcome":sites(m,kind,false,&p["outcome"],&names)})).collect::<Vec<_>>();
                p["evidence"][kind] = Value::Array(evidence);
            }
        }
    }
}

fn sites(m: &Method, kind: &str, guard: bool, part: &Value, names: &HashSet<&str>) -> Vec<Value> {
    let Some(s) = part["text"].as_str() else {
        return vec![];
    };
    let code = kind == "code";
    let pattern = match (code, guard) {
        (true, true) => &GUARD,
        (true, false) => &EFFECT,
        (false, true) => &SETUP,
        (false, false) => &ASSERT,
    };
    let important = tokens(s);
    let aliases = related(&important);
    let mut candidates = vec![];
    let returning = code && !guard && re!(r"(?i)\breturns?\b").is_match(s);
    for (i, line) in m.body.lines().enumerate() {
        let n = m.first + i;
        let line = line.trim();
        if line.starts_with("//")
            || line.starts_with("/*")
            || line.starts_with(['*', '#'])
            || !pattern.is_match(line)
        {
            continue;
        }
        let words = tokens(line);
        let overlap = words.intersection(&important).cloned().collect::<Vec<_>>();
        let mut score = (overlap.len() as f64 + 0.35 * words.intersection(&aliases).count() as f64)
            / ((words.len() + 1) as f64).sqrt();
        if code && !guard && re!(r"\b(?:return|Err|throw|push|remove|insert|save)\b").is_match(line)
        {
            score += 0.2;
        }
        if !code && guard {
            if re!(r"\b([A-Za-z_]\w*)\s*\(")
                .captures_iter(line)
                .any(|m| names.contains(&m[1]))
            {
                score += 1.;
            } else if ASSERT.is_match(line) || line.starts_with('.') {
                score -= 0.4;
            } else if re!(r"\.\w+\(").is_match(line) {
                score += 0.25;
            }
        }
        if returning && m.returns.iter().any(|r| r["line"] == n) {
            score += 3.;
        }
        candidates.push((score, json!({"line":n,"terms":overlap})));
    }
    candidates.sort_by(|x, y| y.0.total_cmp(&x.0));
    candidates.into_iter().take(3).map(|(_, v)| v).collect()
}

#[test]
fn vocabulary_expansion_preserves_polarity() {
    let query = tokens("cacheExpiry should never allow duplicates");
    let expanded = related(&query);
    assert!(expanded.contains("ttl") && expanded.contains("permit"));
    assert!(!expanded.contains("deny") && !expanded.contains("allow"));
    let mut tied = [2.0; 4];
    rescale(&mut tied);
    assert_eq!(tied, [0.0; 4]);
    assert_eq!(top(&tied), vec![0, 1, 2]);
}
