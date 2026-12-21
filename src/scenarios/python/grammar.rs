//! Python's Tree-sitter grammar accepts some Python 2 constructs and tolerates
//! indentation mismatches. Keep these contract errors separate from syntax
//! recovery so an older module can still contribute comments to the inventory.
use super::*;

/// Compare sibling statement indentation with both tab widths used by Python.
/// Ignore comments, multiline continuations, and semicolon-separated statements.
fn indentation(src: &str, suite: Node) -> Option<&'static str> {
    let mut cursor = suite.walk();
    let mut expected = None;
    for child in suite.named_children(&mut cursor) {
        if child.is_extra() || child.is_error() || child.is_missing() {
            continue;
        }
        let start = child.start_byte();
        let prefix = &src[start - child.start_position().column..start];
        if !prefix.bytes().all(|ch| matches!(ch, b' ' | b'\t')) {
            continue;
        }
        let columns =
            prefix.bytes().fold(
                0usize,
                |n, ch| if ch == b'\t' { (n / 8 + 1) * 8 } else { n + 1 },
            );
        let (col, alt) = *expected.get_or_insert((columns, prefix.len()));
        if col == columns && alt != prefix.len() {
            return Some("TabError");
        }
        if col != columns || suite.kind() == "module" && columns > 0 {
            return Some("IndentationError");
        }
    }
    None
}

pub fn syntax_error(src: &str, root: Node) -> Option<&'static str> {
    // Inspect actual tokens, never prose, strings or comments containing code.
    let mut cursor = root.walk();
    loop {
        let n = cursor.node();
        let invalid = match n.kind() {
            "module" | "block" => {
                if let Some(error) = indentation(src, n) {
                    return Some(error);
                }
                false
            }
            // A legacy redirection is still a valid Python 3 bit-shift
            // expression. Only syntax, not runtime validity, matters here.
            "print_statement" => !text(n, src)
                .trim_start_matches("print")
                .trim_start()
                .starts_with(">>"),
            "exec_statement" | "<>" => true,
            "raise_statement" => n
                .named_child(0)
                .is_some_and(|c| c.kind() == "expression_list"),
            "tuple_pattern" => n
                .parent()
                .is_some_and(|p| matches!(p.kind(), "parameters" | "lambda_parameters")),
            "integer" => {
                let raw = text(n, src);
                raw.ends_with(['l', 'L'])
                    || raw.starts_with('0')
                        && raw.bytes().all(|b| b.is_ascii_digit() || b == b'_')
                        && raw.bytes().any(|b| matches!(b, b'1'..=b'9'))
            }
            "string_start" => text(n, src).starts_with('\x60'),
            "identifier" => matches!(text(n, src), "async" | "await"),
            _ => false,
        };
        if invalid {
            return Some("SyntaxError");
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return root.has_error().then_some("SyntaxError");
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn error(src: &str) -> Option<&'static str> {
        let tree = parse(Path::new("module.py"), src).unwrap();
        syntax_error(src, tree.root_node())
    }
    #[test]
    fn legacy_statements_not_strings() {
        for src in [
            "print 'x'",
            "raise Error, value",
            "n=0755",
            "def f((a,b)): pass",
            "flag = x <> y",
        ] {
            assert_eq!(error(src), Some("SyntaxError"), "{src}");
        }
        assert_eq!(
            error("print('print x, 0755')\n# raise X, y\nn = 0o755"),
            None
        );
        assert_eq!(error("print >> stream, 'message'"), None);
    }
    #[test]
    fn mixed_indentation() {
        assert_eq!(error("if ready:\n\tgo()\n \twait()"), Some("TabError"));
        assert_eq!(
            error("if ready:\n   go()\n    wait()"),
            Some("IndentationError")
        );
        assert_eq!(error("if ready:\n    go(\n     12)\n    wait()"), None);
    }
}
