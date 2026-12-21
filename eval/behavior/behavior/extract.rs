//! Extract condition and outcome spans. Preserve necessary conditions, exceptions and Unicode offsets.
use super::*;
pub(crate) fn span(s: &str, a: usize, b: usize) -> Value {
    let Some(raw) = s.get(a..b) else {
        return Value::Null;
    };
    let start = raw.trim_start_matches([' ', '\t', ',', ';', ':']);
    let cut = start.trim_end_matches([' ', '\t', ',', ';', ':', '.']);
    if cut.is_empty() {
        return Value::Null;
    }
    let begin = s[..b - start.len()].chars().count();
    json!({"start":begin,"end":begin+cut.chars().count(),"text":cut,"confidence":null})
}

fn clip(s: &str, a: usize, b: usize, pat: &regex::Regex) -> Value {
    span(s, a, pat.find(&s[a..b]).map_or(b, |m| a + m.start()))
}

fn rules(s: &str) -> Option<(Value, Value)> {
    let imperative = re!(
        r"(?i)^(?:remove|fork|return|reject|keep|create|delete|drop|preserve|replace|update|emit|raise|ignore|clear|skip|retry|validate|append|reset|discard)\b"
    );
    let shared_subject = re!(r"(?i)^(.+?)\s+(?:are|is)\b.*\bbut$");
    let subject = re!(
        r"(?i)(\s+)(?:never|always|must|cannot|should|will|does not|shall|won't|can't|mustn't|do not|may not|returns?|rejects?|requires?|fails?|defaults?|skips?|refuses?|stops?|prevents?|keeps?|continues?|archives?|clears?|removes?|forks?|broadcasts?|allows?|disables?|persists?|drops?|accepts?|deny|denies|permits?|raises?|throws?|yields?|ignores?|refused|preserves?|retains?|overwrites?|replaces?|discards?|truncates?|retry|retries|expires?|times? out|cancels?|rolls? back|normalizes?|sorts?|deduplicates?|validates?|emits?|publish(?:es)?|creates?|deletes?|updates?|inserts?|appends?|enables?|flush(?:es)?|closes?|saves?|stores?|loads?|limits?|caps?|omits?|resets?)\b"
    );
    let trailing = re!(
        r"(?i)\s+(?:if|when|after|whenever|once|before|while|until|as soon as|provided that|as long as|each time|every time)\s+"
    );
    let leading = re!(
        r"(?i)^(?:if|when|after|whenever|once|before|while|until|as soon as|provided that|as long as|each time|every time)\s+[^,;]+[,;]\s*"
    );
    let shorthand = re!(r"\(([^()=]+?)\s+=\s+([^()=]+?)\)");
    let unsupported = re!(
        r"(?i)\b(?:only if|only when|if and only if|unless|except|even if|even when|only after|only before|regardless of whether)\b"
    );
    if unsupported.is_match(s) {
        return None;
    }
    let ((a, b), (c, d)) = if let Some(m) = shorthand.captures(s) {
        let (x, y) = (m.get(1)?, m.get(2)?);
        ((x.start(), x.end()), (y.start(), y.end()))
    } else if let Some(m) = leading.find(s) {
        ((0, m.end()), (m.end(), s.len()))
    } else if let Some(m) = trailing.find(s) {
        (
            (m.start(), s.len()),
            (s[..m.start()].rfind(';').map_or(0, |i| i + 1), m.start()),
        )
    } else if let Some(m) = subject.captures(s) {
        let space = m.get(1)?;
        let start = s[..space.start()].rfind(':').map_or(0, |i| i + 1);
        let end = shared_subject
            .captures(&s[start..space.start()])
            .map_or(space.start(), |m| start + m[1].len());
        ((start, end), (space.end(), s.len()))
    } else if imperative.is_match(s) {
        ((0, 0), (0, s.len()))
    } else {
        return None;
    };
    Some((
        clip(
            s,
            a,
            b,
            re!(r"(?i)\s+so\s+(?:that\s+)?(?:the|a|an|users?|clients?|they|it|we|you)\b"),
        ),
        clip(
            s,
            c,
            d,
            re!(
                r"(?i);\s+|:\s+|,\s+(?:and|but)\s+|\s+so\s+(?:that\s+)?(?:the|a|an|users?|clients?|they|it|we|you)\b"
            ),
        ),
    ))
}

fn clauses(s: &str) -> Option<(Value, Value, String)> {
    let marker = re!(
        r"(?i)\b(?:regardless of whether|in the event that|on condition that|if and only if|provided that|assuming that|except when|only before|as long as|as soon as|every time|only after|each time|only when|even when|except if|whenever|in case|only if|even if|before|unless|after|while|until|when|once|if)\s+"
    );
    let boundary = re!(
        r"(?i);\s+|\s+—\s+|</?(?:li|p)>|\s+so\s+(?:that\s+)?(?:the|a|an|users?|clients?|they|it|we|you)\b"
    );
    let end = |a| clip(s, a, s.len(), boundary);
    let emit =
        |a: Value, b: Value, k: &str| (!a.is_null() && !b.is_null()).then(|| (a, b, k.to_owned()));
    if re!(r"(?i)\bexcept\b")
        .find_iter(s)
        .any(|m| !re!(r"(?i)^\s+(?:if|when)\b").is_match(&s[m.end()..]))
    {
        return None;
    }
    if let Some(m) = re!(r"\(([^()=]+?)\s+=\s+([^()=]+?)\)").captures(s) {
        let (x, y) = (m.get(1)?, m.get(2)?);
        return emit(
            span(s, x.start(), x.end()),
            clip(s, y.start(), y.end(), re!(r"(?i),\s+or\b")),
            "shorthand",
        );
    }
    if let Some(m) =
        re!(r"(?i)\s+((?:expires?|stops?|times? out|ends?|closes?) after \d+\s+\w+)\b").find(s)
        && !marker.is_match(&s[..m.start()])
    {
        return emit(span(s, 0, m.start()), end(m.start()), "subject");
    }
    if re!(r"(?i),\s+(?:true|false|null|none)\s+(?:if|when)\b").is_match(s) {
        return None;
    }
    for m in marker.find_iter(s) {
        let relation = m.as_str().trim().to_lowercase();
        let prefix = &s[..m.start()];
        let mut left = prefix
            .rmatch_indices([';', ':', '—'])
            .next()
            .map_or(0, |(i, c)| i + c.len());
        if !prefix.matches('"').count().is_multiple_of(2) {
            left = left.max(prefix.rfind('"')? + 1);
        }
        if prefix.rfind('(') > prefix.rfind(')') {
            left = left.max(prefix.rfind('(')? + 1);
        }
        let before = &prefix[left..];
        if before.trim().is_empty() {
            let comma = re!(r"[,;]\s+").find_at(s, m.end())?;
            return emit(
                span(s, m.start(), comma.start()),
                end(comma.end()),
                &relation,
            );
        }
        if before.trim_start().to_ascii_lowercase().starts_with("or ") {
            left += before.len() - before.trim_start().len() + 3;
        }
        if re!(r"(?i)\b(?:if|when)\s*$").is_match(before) {
            continue;
        }
        if relation == "after" && boundary.is_match(before) {
            break;
        }
        let mut c = end(m.start());
        if let Some(v) = c["text"].as_str()
            && v.ends_with(')')
            && v.matches(')').count() > v.matches('(').count()
        {
            c = span(s, m.start(), m.start() + v.len() - 1);
        }
        return emit(c, span(s, left, m.start()), &relation);
    }
    if let Some(m) = re!(r"(?i),\s+so\s+").find(s) {
        let left = s[..m.start()].rfind(':').map_or(0, |i| i + 1);
        return emit(span(s, left, m.start()), end(m.end()), "consequence");
    }
    let (c, o) = rules(s)?;
    let relation = if c.is_null() {
        "action"
    } else if c["text"].as_str()?.to_lowercase().starts_with("after ") {
        "after"
    } else {
        "subject"
    };
    Some((c, o, relation.to_owned()))
}

pub(super) fn proposals(s: &str, mode: &str) -> Vec<Value> {
    let pair = if mode == "clauses" {
        clauses(s)
    } else {
        rules(s).map(|(c, o)| (c, o, String::new()))
    };
    let Some((c, o, relation)) = pair.filter(|(_, o, _)| !o.is_null()) else {
        return vec![];
    };
    let overlap = !c.is_null()
        && c["start"].as_u64() < o["end"].as_u64()
        && o["start"].as_u64() < c["end"].as_u64();
    let mut v = json!({"source":mode,"condition":c,"outcome":o,"overlap":overlap});
    if !relation.is_empty() {
        v["relation"] = json!(relation);
    }
    vec![v]
}

#[test]
fn necessary_condition() {
    let s = "A résumé is visible only if published.";
    assert!(proposals(s, "rules").is_empty());
    let row = &proposals(s, "clauses")[0];
    assert_eq!(row["relation"], "only if");
    assert_eq!(row["condition"]["start"], 20);
}

#[test]
fn explicit_timing_negation_and_alternatives() {
    let claim = "If the café closes, the queue must not accept reservations.";
    for mode in ["rules", "clauses"] {
        let p = &proposals(claim, mode)[0];
        assert_eq!(p["condition"]["text"], "If the café closes");
        assert_eq!(
            p["outcome"]["text"],
            "the queue must not accept reservations"
        );
        assert!(!p["overlap"].as_bool().unwrap());
        let a = p["outcome"]["start"].as_u64().unwrap() as usize;
        let b = p["outcome"]["end"].as_u64().unwrap() as usize;
        assert_eq!(
            claim.chars().skip(a).take(b - a).collect::<String>(),
            p["outcome"]["text"]
        );
    }
    let p = &proposals(
        "The cache expires after 3 seconds — re-read the value.",
        "clauses",
    )[0];
    assert_eq!(p["outcome"]["text"], "expires after 3 seconds");
    assert!(proposals("Returns true if available, false if blocked.", "clauses").is_empty());
    assert!(proposals("If the record is missing.", "clauses").is_empty());
}
