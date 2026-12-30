//! Recover explicitly named Sphinx, Google and NumPy docstring parameters.
//! Keep line offsets for defaults that wrap onto the next line.
use regex::Regex;
use std::sync::LazyLock;

pub static DEFAULT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:^|[.(,;]\s*)(?:defaults?(?: value)?|fallback(?: value)?)(?:\s+to\s+|\s+is\s+|\s+of\s+|\s*[:=]\s*|\s+)`{0,2}(-?\d{1,15}(?:\.\d{1,12})?|true|false|['"][\w./-]{1,48}['"])`{0,2}\s*\)?\.?$"#).unwrap()
});

fn strip(line: &str) -> &str {
    let line = line.trim();
    line.strip_suffix("\"\"\"")
        .or_else(|| line.strip_suffix("'''"))
        .unwrap_or(line)
        .trim()
}

pub fn declarations(raw: &str) -> Vec<(usize, String, String, usize)> {
    let lines = re!(r#"^[ruRU]?(?:'{3}|"{3})"#)
        .replace(raw, "")
        .replace('\t', "        ");
    let lines: Vec<_> = lines.lines().collect();
    let mut section = None;
    let mut out = vec![];
    for (i, &line) in lines.iter().enumerate() {
        let claim = strip(line);
        let depth = line.len() - line.trim_start().len();
        if claim.is_empty()
            || line.chars().count() > 512
            || section.is_some_and(|(_, _, indent): (_, _, Option<usize>)| {
                indent.is_some_and(|d| depth > d)
            })
        {
            continue;
        }
        let next = lines.get(i + 1).copied().unwrap_or("");
        let field = re!(
            r"^:(?:param|parameter|arg|argument|keyword|kwarg)\s+(?:[\w.|\[\],]+\s+)?([a-zA-Z_]\w*|\[\w+\])\s*:\s*(.*)$"
        );
        let under = re!(r"^-{3,}$");
        let m = if let Some(m) = field.captures(claim) {
            m
        } else if matches!(
            claim,
            "Args:"
                | "Arguments:"
                | "Parameters:"
                | "Keyword Args:"
                | "Keyword Arguments:"
                | "Keyword Parameters:"
                | "Params:"
        ) {
            section = Some((true, depth, None));
            continue;
        } else if claim == "Parameters" && under.is_match(next.trim()) {
            section = Some((false, depth, (i > 0).then_some(depth)));
            continue;
        } else if let Some((google, header, indent)) = &mut section {
            if !*google && under.is_match(claim) {
                continue;
            }
            let indent = *indent.get_or_insert(depth);
            if depth < indent
                || (*google && depth <= *header)
                || re!(r"^(?:Returns?|Yields?|Raises?|Examples?|Notes?|Warnings?|See Also)\s*:")
                    .is_match(claim)
            {
                section = None;
                continue;
            }
            let re = if *google {
                re!(r"^([a-zA-Z_]\w*)\s*(?:\((?P<type>[^()]+)\))?\s*:\s*(.*)$")
            } else {
                re!(r"^([a-zA-Z_]\w*)\s+:\s+(.+)$")
            };
            let Some(m) = re.captures(claim) else {
                if !*google {
                    section = None;
                }
                continue;
            };
            m
        } else {
            continue;
        };
        let name = m[1].trim_matches(['[', ']']);
        let mut description = m[m.len() - 1].to_string();
        let annotation = m.name("type").map_or("", |c| c.as_str());
        if excluded_parameter(name, &description, annotation) {
            continue;
        }
        if DEFAULT.is_match(annotation) {
            if DEFAULT.is_match(&description) {
                description.clear();
            } else {
                description.push_str(&format!(". {annotation}"));
            }
        }
        let mut offset = 0;
        if next.chars().count() <= 512
            && next.len() - next.trim_start().len() > depth
            && DEFAULT.find(strip(next)).is_some_and(|m| m.start() == 0)
        {
            if DEFAULT.is_match(&description) || DEFAULT.is_match(annotation) {
                description.clear();
            } else {
                description.push_str(&format!(". {}", strip(next)));
                offset = 1;
            }
        }
        out.push((i, name.to_owned(), description, offset));
    }
    out
}

/// Compare literals of the same type. Dynamic defaults may be sentinels.
pub fn literal_default(description: &str, value: &str) -> Option<(String, bool)> {
    let m = DEFAULT.captures(description)?;
    if re!(r"(?i)\b(if|unless|previously|formerly|when|otherwise|depending|except|until|deprecated|historically|prior to)\b").is_match(description){return None}
    let stated = &m[1];
    let string = re!(r#"^(?:'[\w./-]+'|"[\w./-]+")$"#);
    let number = re!(r"^-?\d{1,15}(?:\.\d{1,12})?$");
    let different = if string.is_match(value) && string.is_match(stated) {
        let a = &value[1..value.len() - 1];
        let b = &stated[1..stated.len() - 1];
        if a != b && a.strip_suffix("...").unwrap_or(a) == b.strip_suffix("...").unwrap_or(b) {
            return None;
        }
        a != b
    } else if matches!(value, "True" | "False" | "true" | "false")
        && matches!(stated.to_lowercase().as_str(), "true" | "false")
    {
        !value.eq_ignore_ascii_case(stated)
    } else if number.is_match(value) && number.is_match(stated) {
        fn fixed(s: &str) -> Option<i128> {
            let (int, frac) = s.split_once('.').unwrap_or((s, ""));
            format!("{int}{frac:0<12}").parse().ok()
        }
        fixed(value)? != fixed(stated)?
    } else {
        return None;
    };
    Some((stated.to_string(), different))
}

fn excluded_parameter(name: &str, description: &str, annotation: &str) -> bool {
    const KEYWORDS: &str = "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield";
    KEYWORDS.split_whitespace().any(|keyword| name == keyword)
        || re!(r"(?i)\b(?:deprecated|removed|formerly|obsolete|no longer supported|renamed|previously|superseded|old name|historically)\b").is_match(&format!("{description} {annotation}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn continuation() {
        let items = declarations("Args:\n    value (int): Count.\n        Defaults to 03.");
        assert_eq!(items[0].3, 1);
        assert_eq!(
            literal_default(&items[0].2, "3.0"),
            Some(("03".into(), false))
        );
        assert_eq!(literal_default("When empty, defaults to 1.", "2"), None);
    }
}
