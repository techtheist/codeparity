//! Follow line filtering through local assignments to a returned digest.
//! The comparison is about what the application includes in its input.
use super::*;
fn filtered(expr: N, bindings: &Map<&str, usize>) -> Option<usize> {
    let mut pending = vec![expr];
    while let Some(n) = pending.pop() {
        if let Some(&line) = bindings.get(n.id()) {
            return Some(line);
        }
        if n.is("binary_operator") && n.op(0) == "+" {
            pending.extend([n.at(1), n.at(0)]);
        }
        if n.method() == "encode" {
            pending.push(n.receiver());
        }
        if n.method() != "join" {
            continue;
        }
        let [generator] = *n.args().as_slice() else {
            continue;
        };
        if !matches!(
            generator.kind(),
            "generator_expression" | "list_comprehension"
        ) || generator
            .children()
            .filter(|c| c.is("for_in_clause"))
            .count()
            != 1
        {
            continue;
        }
        let item = generator.field("body").id();
        let clause = generator.at(1);
        if !item.is_empty()
            && clause.field("left").id() == item
            && clause.field("right").method() == "splitlines"
            && let Some(test) = generator.children().find(|n| n.is("if_clause"))
        {
            return Some(test.at(0).line());
        }
    }
    None
}
pub(super) fn check(m: &Module, a: &mut Audit) {
    if m.test || !m.source.contains("hashlib") {
        return;
    }
    for f in m.functions() {
        let doc = f.doc();
        let Some(hit) = re!(r"(?i)\b(?:never collide|cannot collide|collision[- ]free|(?:distinct|different) [\w -]{1,60} (?:different|distinct) (?:digests|hashes))\b").find(doc.text()) else {
            continue;
        };
        let line = doc.line() + doc.text()[..hit.start()].matches('\n').count();
        for block in std::iter::once(f.body()).chain(
            f.body()
                .scope()
                .filter(|n| n.is("except_clause"))
                .filter_map(|n| n.children().last()),
        ) {
            let mut bindings = Map::new();
            for stmt in block.children() {
                if stmt.is("assignment") && stmt.field("left").is("identifier") {
                    let key = stmt.field("left").id();
                    let via = filtered(stmt.field("right"), &bindings);
                    bindings.remove(key);
                    if let Some(row) = via {
                        bindings.insert(key, row);
                    }
                } else if stmt.is("return_statement") {
                    let expr = stmt.at(0);
                    let digest = expr.receiver();
                    if matches!(expr.method(), "digest" | "hexdigest")
                        && digest.receiver().id() == "hashlib"
                        && let [arg] = *digest.args().as_slice()
                    {
                        a.count("comment-digest-filter");
                        if let Some(row) = filtered(arg, &bindings) {
                            a.finding(
                                "comment-digest-filter",
                                f.name(),
                                format!("{} promises distinct hashes but filters lines before hashing. Check whether inputs differing only in removed lines are meant to be equivalent.", f.name()),
                                vec![site(m.path, line, "uniqueness claim"), site(m.path, row, "line filter"), site(m.path, stmt.line(), "returned digest")],
                                "review",
                                None,
                                None,
                            );
                        }
                    }
                    break;
                } else {
                    bindings.clear();
                }
            }
        }
    }
}
#[test]
fn requires_returned_filtered_data() {
    let s = "def identify(s):\n    '''Different entries never collide.'''\n    v=' '.join(x for x in s.splitlines() if x)\n    return hashlib.sha256(v.encode()).hexdigest()";
    for (src, count) in [(s.to_string(), 1), (s.replace("v.encode", "s.encode"), 0)] {
        let t = parse(Path::new("id.py"), &src).unwrap();
        let mut a = Audit::default();
        check(
            &Module::new(Path::new("id.py"), &src, t.root_node()),
            &mut a,
        );
        assert_eq!(a.items.len(), count);
    }
}
