//! Treat every model response as untrusted. Require a target citation and a concrete counterexample.
use super::*;
use codeparity::re;

pub fn schema(p: &Value) -> Value {
    let mut lines: Vec<_> = ranking::numbered_lines(&p["code"])
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();
    lines.push("none".into());
    let short = json!({"type":"string","maxLength":40});
    json!({"type":"object","additionalProperties":false,"required":["code_line","label","input","expected","actual","reason"],"properties":{
 "code_line":{"type":"string","enum":lines},"label":{"type":"string","enum":["agrees","unknown","conflict"]},
 "input":short,"expected":short,"actual":short,"reason":{"type":"string","maxLength":160}}})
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
    if label=="agrees"&&re!(r"(?i)\b(?:contradicts?|contradicting|conflicts? with|inconsistent with) (?:the )?(?:comment|claim|docstring)\b").is_match(reason){return json!({"rejected":"inconsistent_label"})}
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
pub fn classify(row: &Value, p: &Value) -> Value {
    let fields = ["input", "expected", "actual"];
    if row.as_object().is_none_or(|o| o.len() != 6)
        || fields
            .iter()
            .any(|k| row[*k].as_str().is_none_or(|s| s.chars().count() > 40))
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
