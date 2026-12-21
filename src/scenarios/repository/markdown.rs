//! Shared Markdown selectors. Keep shell commands separate from prose and skip historical instructions.
use super::*;
pub fn historical(s: &str) -> bool {
    re!(r"(?i)\b(old|formerly|previously|legacy|replaced|moved|removed|deprecated|renamed|historical|superseded|obsolete|retired|prior to|no longer|outdated|archived|was once)\b").is_match(s)
}
fn excluded(s: &str) -> bool {
    historical(s)
        || re!(r"(?i)\b(?:avoid|incorrect|invalid|wrong|never|do not|don't|cannot|broken|fails?)\b")
            .is_match(s)
}
pub(super) fn fence(s: &str) -> Option<(&str, &str)> {
    re!(r"^ {0,3}(`{3,}|~{3,})\s*(\S*)")
        .captures(s)
        .map(|m| (m.get(1).unwrap().as_str(), m.get(2).unwrap().as_str()))
}
pub fn contents(text: &str, track: bool, mask: bool) -> Vec<(usize, &str, bool)> {
    let mut rows = vec![];
    let (mut block, mut skip, mut shell, mut comment) = (None, None, false, false);
    for (i, line) in numbered(text) {
        if let Some(marker) = block {
            if line.trim() == marker {
                block = None;
            } else if shell && skip.is_none() {
                let cmd = line.trim().strip_prefix("$ ").unwrap_or(line.trim());
                if !(track && re!(r"^cd +[\w./-]+$").is_match(cmd))
                    && (re!(r"(?:^|[;&|]\s*)(?:cd|pushd|popd)\b").is_match(cmd)
                        || cmd.ends_with('\\'))
                {
                    shell = false;
                } else {
                    rows.push((i, cmd, true));
                }
            }
            continue;
        }
        if comment || line.contains("<!--") {
            comment = !line.contains("-->");
            continue;
        }
        if let Some((marker, lang)) = fence(line) {
            block = Some(marker);
            shell = matches!(
                lang.to_lowercase().as_str(),
                "sh" | "shell" | "bash" | "zsh" | "console" | ""
            );
            if track && shell && skip.is_none() {
                rows.push((i, "", true));
            }
            continue;
        }
        if line.starts_with('#') {
            let depth = line.len() - line.trim_start_matches('#').len();
            if skip.is_some_and(|s| depth <= s) {
                skip = None;
            }
            if skip.is_none() && excluded(line) {
                skip = Some(depth);
            }
            continue;
        }
        if skip.is_some() || line.starts_with("    ") || line.starts_with(['\t', '>']) {
            continue;
        }
        let prose = if mask {
            re!(r"`[^`]*`|\[[^\]]*\]\([^)]*\)|@\S+").replace_all(line, "")
        } else {
            line.into()
        };
        if !excluded(&prose) {
            rows.push((i, line, false));
        }
    }
    rows
}
pub fn prose(text: &str) -> Vec<(usize, &str)> {
    let (mut block, mut skip) = (None, None);
    let mut rows = vec![];
    for (line, raw) in numbered(text) {
        if let Some(marker) = raw
            .trim_start()
            .get(..3)
            .filter(|m| matches!(*m, "```" | "~~~"))
        {
            if block == Some(marker) {
                block = None;
            } else if block.is_none() {
                block = Some(marker);
            }
            continue;
        }
        if block.is_some() {
            continue;
        }
        if raw.starts_with('#') {
            let depth = raw.len() - raw.trim_start_matches('#').len();
            if skip.is_some_and(|s| depth <= s) {
                skip = None;
            }
            if skip.is_none() && historical(raw) {
                skip = Some(depth);
            }
        }
        rows.push((line, if skip.is_some() { "#" } else { raw }));
    }
    rows
}
#[test]
fn maintained_sections() {
    let data = "# Removed\nRun npm\n## New\nRun bun\n# Build\n```sh\n$ make test\ncd \"$dir\"\nmake check\n```\nSee `old/foo.md`";
    assert_eq!(
        contents(data, false, true),
        vec![(7, "make test", true), (11, "See `old/foo.md`", false)]
    );
}

pub fn reference_section<'a>(text: &'a str, title: &regex::Regex) -> Vec<(usize, &'a str)> {
    let (mut active, mut skip, mut block, mut comment) = (None, None, None, false);
    let mut rows = vec![];
    for (i, s) in numbered(text) {
        if let Some(marker) = block {
            if s.trim() == marker {
                block = None;
            }
            continue;
        }
        if comment || s.contains("<!--") {
            comment = !s.contains("-->");
            continue;
        }
        if let Some((marker, _)) = fence(s) {
            block = Some(marker);
            continue;
        }
        if s.len() > 2048 || s.starts_with("    ") || s.starts_with(['\t', '>']) {
            continue;
        }
        if let Some(m) = re!(r"^(#{1,6})\s+(.+?)\s*#*\s*$").captures(s) {
            let depth = m[1].len();
            let heading = m[2].trim_end_matches(':');
            if active.is_some_and(|d| depth <= d) {
                active = None;
            }
            if skip.is_some_and(|d| depth <= d) {
                skip = None;
            }
            if skip.is_none()
                && (excluded(heading)
                    || re!(r"(?i)\b(examples?|partial|selected|tutorials?|quick ?start)\b")
                        .is_match(heading))
            {
                skip = Some(depth);
            }
            if active.is_none() && skip.is_none() && title.is_match(heading) {
                active = Some(depth);
            }
        }
        if active.is_some()
            && skip.is_none()
            && !s.trim().is_empty()
            && !historical(&re!(r"`[^`]*`").replace_all(s, ""))
        {
            rows.push((i, s));
        }
    }
    rows
}
