//! Compare explicit quantities after exact unit conversion. For conditional claims
//! a concrete integer witness must violate the documented implication.
use super::*;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
struct Decimal(i128, i32);
impl Decimal {
    fn scaled(mut self, factor: i128) -> Self {
        self.0 *= factor;
        if self.0 == 0 {
            return Self(0, 0);
        }
        while self.0 % 10 == 0 {
            self.0 /= 10;
            self.1 += 1;
        }
        self
    }
}
fn numeric(s: &str) -> Option<Decimal> {
    if s.len() > 120
        || s.matches('*').count() > 3
        || s.bytes().filter(u8::is_ascii_digit).count() > 18
    {
        return None;
    }
    let mut result = Decimal(1, 0);
    for term in s.split('*') {
        let term = term.trim();
        if !re!(r"^[0-9][0-9_]{0,15}(?:\.[0-9]{1,9})?$").is_match(term) {
            return None;
        }
        result.0 *= term.replace(['_', '.'], "").parse::<i128>().ok()?;
        result.1 -= term.split_once('.').map_or(0, |(_, s)| s.len() as i32);
    }
    Some(result.scaled(1))
}
fn unit(name: &str) -> Option<(bool, i128)> {
    fn lookup(token: &str) -> Option<(bool, i128)> {
        Some(match token {
            "ns" | "nanosecond" => (true, 1),
            "us" | "µs" | "microsecond" => (true, 1000),
            "ms" | "millis" | "millisecond" | "msec" => (true, 1_000_000),
            "second" | "sec" | "s" => (true, 1_000_000_000),
            "minute" | "min" => (true, 60_000_000_000),
            "hour" | "hr" => (true, 3_600_000_000_000),
            "day" => (true, 86_400_000_000_000),
            "week" => (true, 604_800_000_000_000),
            "byte" => (false, 1),
            "kib" | "kibibyte" => (false, 1 << 10),
            "mib" | "mebibyte" => (false, 1 << 20),
            "gib" | "gibibyte" => (false, 1 << 30),
            "tib" | "tebibyte" => (false, 1 << 40),
            _ => return None,
        })
    }
    let part = name.rsplit(['.', '_']).next()?;
    if let Some(unit) = lookup(&part.to_lowercase()) {
        return Some(unit);
    }
    let token = re!(r"([a-z])([A-Z])")
        .replace_all(part, "${1}_${2}")
        .rsplit('_')
        .next()?
        .to_lowercase();
    lookup(&token).or_else(|| lookup(token.strip_suffix('s')?))
}

fn seconds(claim: &str) -> Option<i128> {
    let c = re!(
        r"(?i)^Unix seconds at ([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z$"
    )
    .captures(claim)?;
    let [year, month, day, hour, min, s] = c.extract::<6>().1.map(|v| v.parse::<i128>().unwrap());
    if year < 1 || !(1..=12).contains(&month) || hour > 23 || min > 59 || s > 59 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let months = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let i = month as usize - 1;
    if !(1..=months[i]).contains(&day) {
        return None;
    }
    let before = |y: i128| 365 * y + y / 4 - y / 100 + y / 400;
    let days = before(year - 1) - before(1969) + months[..i].iter().sum::<i128>() + day - 1;
    Some(days * 86400 + hour * 3600 + min * 60 + s)
}
pub(super) fn literal(n: N, label: &str, claim: &str) -> Option<Check> {
    if label.is_empty() {
        return None;
    }
    let value = n.f("value").or_else(|| n.f("right"))?;
    let raw = if value.kind() == "decimal_integer_literal" {
        value.s().trim_end_matches(['L', 'l'])
    } else {
        value.s()
    };
    let mut actual = numeric(raw)?;
    let claim = claim.trim_matches(['.', ' ']).replace('`', "");
    if let Some(expected) = seconds(&claim) {
        return Some(Check(
            "comment-epoch",
            label.into(),
            value.row(),
            Some(actual != Decimal(expected, 0).scaled(1)),
            format!(
                "The documented UTC date corresponds to {expected} Unix seconds. {label} is {}.",
                raw.replace('_', "")
            ),
        ));
    }
    let primary = re!(
        r"(?i)^(?:(?:the )?default(?: value)?(?: is| of| to|s to)?\s*[:=]?\s*|(?:limit|timeout|maximum|minimum|cap|capacity|threshold|interval|delay|duration|ttl|expiry|batch size|fallback|initial value)\s*[:=]\s*)([0-9][0-9_]{0,15}(?:\.[0-9]{1,9})?)\s*(milliseconds?|ms|millis|seconds?|secs?|s|minutes?|mins?|hours?|bytes?|KiB|MiB|GiB|TiB|(?:kibi|mebi|gibi|tebi)bytes?|ns|µs|us|msecs?|hrs?|days?|weeks?|(?:nano|micro)seconds?)?$"
    );
    let alternate = re!(
        r"(?i)^([0-9][0-9_]{0,15}(?:\.[0-9]{1,9})?)[ -]*(milliseconds?|ms|millis|seconds?|secs?|s|minutes?|mins?|hours?|bytes?|KiB|MiB|GiB|TiB|(?:kibi|mebi|gibi|tebi)bytes?|ns|µs|us|msecs?|hrs?|days?|weeks?|(?:nano|micro)seconds?)(?: +[a-z -]{1,50})?$"
    );
    let m = primary
        .captures(&claim)
        .or_else(|| alternate.captures(&claim))?;
    let stated = &m[1];
    let units = m.get(2).map_or("", |m| m.as_str());
    let mut expected = numeric(stated)?;
    if !units.is_empty() {
        if re!(r"(?i)\b(?:in|as|expressed|stored|converted|by default|per)\b").is_match(&claim)
            || re!(r"^(?:ONE|TWO|THREE|FOUR|FIVE|TEN|THIRTY|SIXTY)_\w+$")
                .is_match(label.rsplit('.').next()?)
        {
            return None;
        }
        let src = unit(units)?;
        let dest = unit(label)?;
        if src.0 != dest.0 {
            return None;
        }
        expected = expected.scaled(src.1);
        actual = actual.scaled(dest.1);
    }
    Some(Check(
        "comment-value",
        label.into(),
        value.row(),
        Some(actual != expected),
        format!(
            "Comment gives {stated} {units} for {label}. The assigned value is {}.",
            value.s()
        )
        .replace("  ", " "),
    ))
}
fn eval(op: &str, a: i64, b: i64) -> bool {
    match op {
        "<" => a < b,
        ">" => a > b,
        "<=" => a <= b,
        ">=" => a >= b,
        "==" => a == b,
        "!=" => a != b,
        _ => unreachable!(),
    }
}
pub(super) fn guard(n: N, label: &str, claim: &str) -> Option<Check> {
    let cond = n.f("condition")?;
    if cond.s().len() > 120 {
        return None;
    }
    let clean = claim.replace('`', "");
    let g =
        re!(r"(?i)^(?:if|when|while)\s+([A-Za-z_]\w*)\s*(>=|<=|==|!=|>|<)\s*(-?\d{1,16})[:.]?$")
            .captures(&clean)?;
    let v = re!(r"^([A-Za-z_]\w*)\s*(>=|<=|==|!=|>|<)\s*(-?\d{1,16})$")
        .captures(cond.s().trim_matches(['(', ')', ' ']))?;
    if g[1] != v[1] {
        return None;
    }
    let a = g[3].parse::<i64>().ok()?;
    let b = v[3].parse::<i64>().ok()?;
    let witness = [a, b, a + 1, b + 1, a - 1, b - 1]
        .into_iter()
        .find(|&i| eval(&g[2], i, a) != eval(&v[2], i, b));
    let given = format!("{} {} {a}", &g[1], &g[2]);
    Some(Check(
        "comment-condition",
        format!("{label}/{given}"),
        cond.row(),
        Some(witness.is_some()),
        format!(
            "Comment says {given}. The guard uses {}. They differ at {} = {}.",
            &v[0],
            &g[1],
            witness.unwrap_or_default()
        ),
    ))
}
pub(super) fn boundary(n: N, label: &str, claim: &str, stmt: N) -> Option<Check> {
    let clean = claim.replace('`', "");
    let m=re!(r"(?i)^(?:always )?returns? (true|false) (if and only if|exactly when|exactly if|only if|only when|if|when|whenever|provided that) (?:the )?([a-zA-Z_]\w*) is ([a-z ]+) (-?\d{1,15})\.?$").captures(&clean)?;
    let expr = re!(r"^(?:return\s+)?([a-zA-Z_]\w*)\s*(>=|<=|==|!=|>|<)\s*(-?\d{1,15});?$")
        .captures(stmt.s())?;
    if expr[1] != m[3] || !parameters(n)?.contains(&m[3]) {
        return None;
    }
    let op = match m[4].to_ascii_lowercase().as_str() {
        "at least" | "no less than" | "not less than" | "greater than or equal to" => ">=",
        "at most" | "no more than" | "not greater than" | "less than or equal to" => "<=",
        "greater than" | "above" | "more than" | "over" | "strictly greater than" => ">",
        "less than" | "below" | "under" | "fewer than" | "strictly less than" => "<",
        "equal to" | "exactly" => "==",
        "not equal to" => "!=",
        _ => return None,
    };
    let expected = m[1].eq_ignore_ascii_case("true");
    let link = m[2].to_lowercase();
    let a = m[5].parse::<i64>().ok()?;
    let b = expr[3].parse::<i64>().ok()?;
    let mut result = Check(
        "comment-return-boundary",
        label.into(),
        stmt.row(),
        None,
        String::new(),
    );
    for i in [a, b, a + 1, a - 1, b + 1, b - 1] {
        let condition = eval(op, i, a);
        let actual = eval(&expr[2], i, b);
        if condition && actual != expected && !link.starts_with("only ")
            || !condition
                && actual == expected
                && !matches!(link.as_str(), "if" | "when" | "whenever" | "provided that")
        {
            result.3 = Some(true);
            result.4 = format!(
                "{label} returns {} at {} = {i}, inconsistent with “{claim}”.",
                if actual { "True" } else { "False" },
                &m[3]
            );
            break;
        }
    }
    Some(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_decimal_and_units() {
        assert_eq!(numeric("0.1 * 3"), numeric("0.30"));
        assert_eq!(unit("CACHE_MiB"), unit("mebibytes"));
        assert_ne!(unit("SIZE_BYTES"), unit("TIME_MS"));
        assert_eq!(seconds("Unix seconds at 1970-01-01T00:01:00Z"), Some(60));
    }
}
