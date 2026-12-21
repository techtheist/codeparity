//! Thin Python grammar adapter. Strip redundant parentheses and statement
//! wrappers so the contract checks deal with Python expressions directly.
use super::*;

#[derive(Clone, Copy)]
pub(crate) struct N<'a> {
    pub node: Option<Node<'a>>,
    source: &'a str,
}
#[derive(Clone, Copy)]
pub(crate) struct Param<'a> {
    pub name: &'a str,
    pub ty: N<'a>,
    pub default: N<'a>,
    pub line: usize,
    pub pos_only: bool,
    pub kw_only: bool,
}
impl<'a> N<'a> {
    pub fn new(node: Node<'a>, source: &'a str) -> Self {
        Self {
            node: Some(node),
            source,
        }
    }
    fn wrap(self, node: Option<Node<'a>>) -> Self {
        let mut n = Self {
            node,
            source: self.source,
        };
        while matches!(
            n.kind(),
            "expression_statement" | "parenthesized_expression"
        ) && n.node.unwrap().named_child_count() == 1
        {
            n.node = n.node.unwrap().named_child(0);
        }
        n
    }
    pub fn some(self) -> bool {
        self.node.is_some()
    }
    pub fn is(self, k: &str) -> bool {
        self.kind() == k
    }
    pub fn kind(self) -> &'static str {
        self.node.map_or("", |n| n.kind())
    }
    pub fn text(self) -> &'a str {
        self.node.map_or("", |n| text(n, self.source))
    }
    pub fn line(self) -> usize {
        self.node.map_or(0, row)
    }
    pub fn end(self) -> usize {
        self.node.map_or(0, |n| n.end_position().row + 1)
    }
    pub fn field(self, k: &str) -> Self {
        self.wrap(self.node.and_then(|n| n.child_by_field_name(k)))
    }
    pub fn parent(self) -> Self {
        Self {
            node: self.node.and_then(|n| n.parent()),
            source: self.source,
        }
    }
    pub fn children(self) -> impl Iterator<Item = Self> {
        let mut i = 0;
        std::iter::from_fn(move || {
            loop {
                let child = self.node?.named_child(i)?;
                i += 1;
                if child.kind() != "comment" {
                    return Some(self.wrap(Some(child)));
                }
            }
        })
    }
    pub fn at(self, i: usize) -> Self {
        self.children().nth(i).unwrap_or_else(|| self.wrap(None))
    }
    pub fn walk(self) -> impl Iterator<Item = Self> {
        self.traverse(false)
    }
    pub fn scope(self) -> impl Iterator<Item = Self> {
        self.traverse(true)
    }
    fn traverse(self, scope: bool) -> impl Iterator<Item = Self> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let n = stack.pop()?;
            let start = stack.len();
            if !scope
                || !matches!(
                    n.kind(),
                    "function_definition" | "class_definition" | "lambda" | "decorated_definition"
                )
            {
                stack.extend(n.children());
                stack[start..].reverse();
            }
            Some(n)
        })
    }
    pub fn name(self) -> &'a str {
        self.field("name").text()
    }
    pub fn id(self) -> &'a str {
        if self.is("identifier") {
            self.text()
        } else {
            ""
        }
    }
    pub fn definition(self) -> Self {
        if self.is("decorated_definition") {
            self.field("definition")
        } else {
            self
        }
    }
    pub fn decorated(self) -> bool {
        self.parent().is("decorated_definition")
    }
    pub fn decorators(self) -> impl Iterator<Item = Self> {
        self.parent()
            .children()
            .filter(move |n| self.decorated() && n.is("decorator"))
            .map(|n| n.at(0))
    }
    pub fn sync(self) -> bool {
        self.is("function_definition") && self.text().starts_with("def")
    }
    pub fn body(self) -> Self {
        self.field("body")
    }
    pub fn doc(self) -> Self {
        let n = self.body().at(0);
        if n.is("string") && !n.at(0).text().contains(['b', 'B', 'f', 'F']) {
            n
        } else {
            self.wrap(None)
        }
    }
    pub fn statements(self) -> Vec<Self> {
        self.body()
            .children()
            .skip(usize::from(self.doc().some()))
            .collect()
    }
    pub fn params(self) -> Vec<Param<'a>> {
        let mut params: Vec<Param> = Vec::new();
        let mut kw_only = false;
        for p in self.field("parameters").children() {
            if p.is("positional_separator") {
                for arg in &mut params {
                    arg.pos_only = true;
                }
                continue;
            }
            if p.is("keyword_separator") || p.text().starts_with('*') {
                kw_only = true;
                continue;
            }
            let name = if p.is("identifier") {
                p.id()
            } else if p.name().is_empty() {
                p.at(0).id()
            } else {
                p.name()
            };
            if !name.is_empty() {
                params.push(Param {
                    name,
                    ty: p.field("type"),
                    default: p.field("value"),
                    line: p.line(),
                    pos_only: false,
                    kw_only,
                });
            }
        }
        params
    }
    pub fn func(self) -> Self {
        self.field("function")
    }
    pub fn method(self) -> &'a str {
        self.func().field("attribute").text()
    }
    pub fn receiver(self) -> Self {
        self.func().field("object")
    }
    pub fn arguments(self) -> Self {
        self.field("arguments")
    }
    pub fn args(self) -> Vec<Self> {
        let args = self.arguments();
        if args.is("generator_expression") {
            return vec![args];
        }
        args.children()
            .filter(|n| !matches!(n.kind(), "keyword_argument" | "dictionary_splat"))
            .collect()
    }
    pub fn keywords(self) -> impl Iterator<Item = Self> {
        self.arguments()
            .children()
            .filter(|n| matches!(n.kind(), "keyword_argument" | "dictionary_splat"))
    }
    pub fn kw(self, key: &str) -> Self {
        self.keywords()
            .find(|n| n.name() == key)
            .map_or(self.wrap(None), |k| k.field("value"))
    }
    pub fn op(self, i: usize) -> &'a str {
        if let (Some(l), Some(r)) = (self.at(i).node, self.at(i + 1).node) {
            self.source
                .get(l.end_byte()..r.start_byte())
                .unwrap_or("")
                .trim()
        } else {
            ""
        }
    }
    pub fn string(self) -> Option<String> {
        if self.is("concatenated_string") {
            return self.children().map(Self::string).collect();
        }
        if !self.is("string") {
            return None;
        }
        let raw = self.text();
        let start = self.at(0).text();
        if start.contains(['b', 'B', 'f', 'F']) {
            return None;
        }
        let s = raw.get(
            start.len()
                ..raw
                    .len()
                    .checked_sub(start.trim_start_matches(['u', 'U', 'r', 'R']).len())?,
        )?;
        if start.contains(['r', 'R']) || !s.contains('\\') {
            return Some(s.into());
        }
        let mut chars = s.chars();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            out.push(match chars.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '\n' => continue,
                c @ ('\\' | '\'' | '"') => c,
                c @ ('x' | 'u' | 'U') => {
                    let len = match c {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let digits: String = chars.by_ref().take(len).collect();
                    if digits.len() != len {
                        return None;
                    }
                    char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
                }
                _ => return None,
            });
        }
        Some(out)
    }
}
pub(super) fn expression<T>(src: &str, f: impl FnOnce(N<'_>) -> Option<T>) -> Option<T> {
    if src.chars().count() > 512 {
        return None;
    }
    let t = parse(Path::new("expr.py"), src)?;
    let root = N::new(t.root_node(), src);
    if t.root_node().has_error() || root.children().count() != 1 {
        return None;
    }
    f(root.at(0))
}

pub(super) fn quote(v: &str) -> String {
    let q = if v.contains('\'') && !v.contains('"') {
        '"'
    } else {
        '\''
    };
    format!(
        "{q}{}{q}",
        v.replace('\\', "\\\\").replace(q, &format!("\\{q}"))
    )
}
pub(super) fn py_path(p: &Path) -> String {
    format!("PosixPath({})", quote(&p.to_string_lossy()))
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Scalar {
    Null,
    Bool(bool),
    Int(i128),
    Str(String),
    Error(String),
}
use Scalar::*;
impl Scalar {
    pub fn parse(n: N) -> Option<Self> {
        match n.kind() {
            "string" | "concatenated_string" => {
                let s = n.string()?;
                (s.chars().count() <= 80 && !s.chars().any(char::is_control)).then_some(Str(s))
            }
            "integer" => {
                let s = n.text().replace('_', "").to_lowercase();
                let v = match s.get(..2) {
                    Some("0x") => u64::from_str_radix(&s[2..], 16),
                    Some("0b") => u64::from_str_radix(&s[2..], 2),
                    Some("0o") => u64::from_str_radix(&s[2..], 8),
                    _ => s.parse(),
                }
                .ok()?;
                Some(Int(v.into()))
            }
            "unary_operator" if n.text().starts_with('-') && n.at(0).is("integer") => {
                Some(Int(-Self::parse(n.at(0))?.integer()?))
            }
            "true" => Some(Bool(true)),
            "false" => Some(Bool(false)),
            "none" => Some(Null),
            _ => None,
        }
    }
    pub fn integer(&self) -> Option<i128> {
        if let Int(i) = self { Some(*i) } else { None }
    }
    pub fn same(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
    pub fn truth(&self) -> bool {
        match self {
            Null | Bool(false) | Int(0) => false,
            Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    pub fn repr(&self) -> String {
        match self {
            Bool(true) => "True".into(),
            Bool(false) => "False".into(),
            Int(i) => i.to_string(),
            Null => "None".into(),
            Str(s) => quote(s),
            Error(e) => format!("raises {e}"),
        }
    }
    pub fn json(&self) -> Value {
        match self {
            Null => Value::Null,
            Bool(b) => json!(b),
            Int(i) => i.to_string().parse().unwrap_or_default(),
            Str(s) => json!(s),
            Error(_) => json!(self.repr()),
        }
    }
}
