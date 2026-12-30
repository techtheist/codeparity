//! Treat every model response as untrusted. Require a target citation and a concrete counterexample.
use super::*;
use codeparity::re;
use serde::Serialize;

const INPUT_LIMIT: usize = 128;
const OUTCOME_LIMIT: usize = 40;

// Grammar-constrained servers can generate fields in schema order. Serializing
// through a Value sorts keys and makes them guess "actual" before the verdict.
#[derive(Serialize)]
struct Properties {
    code_line: Value,
    label: Value,
    input: Value,
    expected: Value,
    actual: Value,
    reason: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Schema {
    r#type: &'static str,
    additional_properties: bool,
    required: [&'static str; 6],
    properties: Properties,
}

pub fn schema(p: &Value) -> impl Serialize {
    let mut lines: Vec<_> = ranking::numbered_lines(&p["code"])
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();
    lines.push("none".into());
    let string = |limit| json!({"type":"string","maxLength":limit});
    Schema {
        r#type: "object",
        additional_properties: false,
        required: [
            "code_line",
            "label",
            "input",
            "expected",
            "actual",
            "reason",
        ],
        properties: Properties {
            code_line: json!({"type":"string","enum":lines}),
            label: json!({"type":"string","enum":["agrees","unknown","conflict"]}),
            input: string(INPUT_LIMIT),
            expected: string(OUTCOME_LIMIT),
            actual: string(OUTCOME_LIMIT),
            reason: string(160),
        },
    }
}

fn is_python(p: &Value) -> bool {
    p["code_path"]
        .as_str()
        .or_else(|| p["path"].as_str())
        .is_some_and(|s| s.ends_with(".py"))
}
fn unknown(reason: &str) -> Value {
    json!({"label":"unknown","reason":reason,"code_line":"none"})
}
pub fn validate(row: &Value, p: &Value) -> Value {
    let bad = json!({"rejected":"invalid_evidence"});
    let (Some(line), Some(label), Some(reason)) = (
        row["code_line"].as_str(),
        row["label"].as_str(),
        row["reason"].as_str(),
    ) else {
        return bad;
    };
    if !matches!(label, "agrees" | "unknown" | "conflict")
        || !(1..=160).contains(&reason.trim().chars().count())
        || if line == "none" {
            label != "unknown"
        } else {
            p["code"].get(line).is_none()
        }
    {
        return bad;
    }
    if label == "agrees" && contradicts_claim(reason) {
        return json!({"rejected":"inconsistent_label"});
    }
    if label == "conflict" && is_python(p) {
        let later = ranking::numbered_lines(&p["code"]).iter().any(|(n, s)| {
            *n > line.parse().unwrap_or_default() && s.trim_start().starts_with("return ")
        });
        if (later || p.get("context").is_some())
            && re!(r"^[a-zA-Z_][\w, ]*\s*=([^=]|$)")
                .is_match(p["code"][line].as_str().unwrap_or_default().trim())
        {
            return json!({"label":"unknown","code_line":line,"reason":"The citation shows an intermediate assignment. A later return may change the result."});
        }
    }
    json!({"label":label,"code_line":line,"reason":reason})
}
fn contradicts_claim(reason: &str) -> bool {
    re!(r"(?i)\b(?:contradicts?|contradicting|conflicts? with|inconsistent with) (?:the )?(?:comment|claim|docstring)\b").is_match(reason)
}

fn literal(s: &str) -> Option<Value> {
    match s.to_ascii_lowercase().as_str() {
        "false" => Some(json!(false)),
        "true" => Some(json!(true)),
        "null" | "none" => Some(Value::Null),
        _ if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 => {
            Some(json!(&s[1..s.len() - 1]))
        }
        _ => serde_json::from_str(s).ok(),
    }
}
fn refuted(p: &Value, input: &str, actual: &str) -> Option<bool> {
    if !is_python(p) {
        return None;
    }
    let src = ranking::body(&p["code"]);
    let args = re!(r"^def\s+(\w+)\s*\(\s*(\w+)").captures(&src)?;
    let value = if let Some(m) = re!(r"^(\w+)\s*=\s*(.+)$").captures(input) {
        if m[1] != args[2] {
            return None;
        }
        literal(&m[2])?
    } else if let Some(m) = re!(r"^(\w+)\((.*)\)$").captures(input) {
        if m[1] != args[1] {
            return None;
        }
        literal(&m[2])?
    } else {
        literal(input)?
    };
    Some(python::outcome(&src, &value)? != literal(actual)?)
}
fn compatible(claim: &str, actual: &str) -> bool {
    let claim = claim
        .trim_matches([' ', '\t', '\n', '\r', '#', '/', '*', '\'', '"'])
        .replace(char::from(96), "")
        .to_lowercase();
    let Some(m) =
        re!(r"^returns? (true|false) (only if|only when|if|when) ([^.;\n]+)\.?$").captures(&claim)
    else {
        return false;
    };
    !m[3].starts_with("and only if")
        && matches!(actual.to_ascii_lowercase().as_str(), "true" | "false")
        && actual.eq_ignore_ascii_case(&m[1]) != m[2].starts_with("only")
}
// One literal elsewhere in a list cannot establish a missing or unrecognized
// assignment. Allow bare names from the evidence (e.g. enum variants).
fn incomplete_input(input: &str, packet: &Value) -> bool {
    if input.ends_with([',', '=']) {
        return true;
    }
    let code = ranking::body(&packet["code"]);
    let claim = packet["comment"].as_str().unwrap_or_default();
    // Commas and equals signs inside string literals are data.
    let masked = re!(r#""(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'"#).replace_all(input, r#""""#);
    masked.split(',').any(|part| {
        let Some((name, value)) = part.split_once('=') else {
            return false;
        };
        if !re!(r"^\w+$").is_match(name.trim()) {
            return false;
        }
        let value = value.trim();
        value.is_empty()
            || (re!(r"^[a-zA-Z_]\w*$").is_match(value)
                && !matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "false" | "none" | "null" | "nil" | "unset" | "empty"
                )
                && !re!(r"\w+")
                    .find_iter(&code)
                    .chain(re!(r"\w+").find_iter(claim))
                    .any(|word| word.as_str() == value))
    })
}

pub fn classify(row: &Value, p: &Value) -> Value {
    let fields = ["input", "expected", "actual"];
    if row.as_object().is_none_or(|o| o.len() != 6)
        || fields
            .iter()
            .zip([INPUT_LIMIT, OUTCOME_LIMIT, OUTCOME_LIMIT])
            .any(|(k, limit)| row[*k].as_str().is_none_or(|s| s.chars().count() > limit))
    {
        return json!({"rejected":"invalid_evidence"});
    }
    let mut out = validate(row, p);
    if out["label"] != "conflict" {
        return out;
    }
    let [input, expected, actual] = fields.map(|k| row[k].as_str().unwrap().trim());
    if [input, expected, actual].iter().any(|s| {
        matches!(
            s.to_lowercase().as_str(),
            "" | "?" | "unknown" | "unclear" | "n/a" | "unspecified" | "not specified"
        )
    }) || expected == actual
        || matches!(
            expected.to_lowercase().as_str(),
            "true" | "false" | "none" | "null"
        ) && expected.eq_ignore_ascii_case(actual)
        || !re!(r#"(?i)(?:^|[^\w])\d|['"]|[\[{]|\(\)|\b(?:true|false|null|none|nil|empty)\b"#)
            .is_match(input)
    {
        return unknown("No specific counterexample with distinct outcomes.");
    }
    if incomplete_input(input, p) {
        return unknown("The input includes an incomplete or unsupported assignment.");
    }
    if compatible(p["comment"].as_str().unwrap_or_default(), actual) {
        return unknown("The proposed result is compatible with this one-way condition.");
    }
    if refuted(p, input, actual) == Some(true) {
        return unknown("The static trace disagrees with the proposed outcome.");
    }
    out["counterexample"] = json!({"input":input,"expected":expected,"actual":actual});
    out["reason"] = json!(format!("For {input}, expected {expected}, got {actual}."));
    out
}
pub fn with_traces(p: &Value) -> Value {
    let mut packet = p.clone();
    if is_python(p) {
        let traces = python::traces(&ranking::body(&p["code"]));
        if traces.is_object() {
            packet["static_results"] = traces;
        }
    }
    packet
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_concrete_assignments_in_multi_condition_examples() {
        let packet =
            json!({"path":"progress.rs", "code":{"17":"if self == Self::Auto", "23":"Self::Off"}});
        let check = |input: &str| {
            classify(
                &json!({"label":"conflict","code_line":"23","input":input,
            "expected":"Auto","actual":"Off","reason":"Check the guard."}),
                &packet,
            )
        };
        for input in [
            "Auto, interactive_review=true, stdout=tt",
            "self=Auto, interactive_review=true, CI=,",
            "a=true, b=, c=1",
        ] {
            assert_eq!(check(input)["label"], "unknown", "{input}");
        }
        for input in [
            "self=Auto, interactive_review=true, stdout=true, stderr=true, CI=unset",
            r#"a=true, b="x,y=abc,z""#,
        ] {
            assert_eq!(check(input)["counterexample"]["input"], input);
        }
        assert_eq!(
            check(&"1".repeat(INPUT_LIMIT + 1))["rejected"],
            "invalid_evidence"
        );
    }

    #[test]
    fn managed_schema_requests_the_verdict_before_outcomes() {
        let packet = json!({"code":{"23":"Self::Off"}});
        let schema = schema(&packet);
        let request = ChatRequest {
            body: &json!({}),
            response_format: Some(ResponseFormat::JsonObject {
                schema: Some(schema),
            }),
        };
        let wire = serde_json::to_string(&request).unwrap();
        let properties = wire.split_once(r#""properties":"#).unwrap().1;
        assert!(properties.find(r#""label""#).unwrap() < properties.find(r#""actual""#).unwrap());
        let body: Value = serde_json::from_str(&wire).unwrap();
        let fields = &body["response_format"]["schema"]["properties"];
        assert_eq!(fields["code_line"]["enum"], json!(["23", "none"]));
        assert_eq!(fields["input"]["maxLength"], INPUT_LIMIT);
        assert_eq!(fields["expected"]["maxLength"], OUTCOME_LIMIT);
        assert_eq!(fields["actual"]["maxLength"], OUTCOME_LIMIT);
    }

    #[test]
    fn reject_false_counterexamples() {
        let mut p = json!({"path":"a.py","code":{"1":"def check(n):","3":"    return n >= 7"}});
        let answer = json!({"label":"conflict","code_line":"3","input":"n=7","expected":"true","actual":"false","reason":"Boundary."});
        assert_eq!(classify(&answer, &p)["label"], "unknown");
        p["code"]["3"] = json!("    return n > 7");
        assert_eq!(classify(&answer, &p)["label"], "conflict");
        p["comment"] = json!("Returns true only if n is positive.");
        assert_eq!(classify(&answer, &p)["label"], "unknown");
        assert_eq!(
            classify(&answer, &json!({"code":{"4":"return false"}}))["rejected"],
            "invalid_evidence"
        );
    }
}
