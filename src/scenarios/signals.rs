//! Vocabulary for retrieving evidence. A term match alone cannot establish a conflict.
use regex::Regex;
use std::sync::LazyLock;
pub static BEHAVIOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:regardless of whether|in the event that|on condition that|if and only if|provided that|assuming that|except when|only before|as long as|as soon as|every time|only after|each time|only when|even when|except if|whenever|in case|only if|even if|before|unless|after|while|until|when|once|if|never|always|must|cannot|should|will|does not|shall|won't|can't|mustn't|do not|may not|returns?|rejects?|requires?|fails?|defaults?|skips?|refuses?|stops?|prevents?|keeps?|continues?|archives?|clears?|removes?|forks?|broadcasts?|allows?|disables?|persists?|drops?|accepts?|deny|denies|permits?|raises?|throws?|yields?|ignores?|refused|preserves?|retains?|overwrites?|replaces?|discards?|truncates?|retry|retries|expires?|times? out|cancels?|rolls? back|normalizes?|sorts?|deduplicates?|validates?|emits?|publish(?:es)?|creates?|deletes?|updates?|inserts?|appends?|enables?|flush(?:es)?|closes?|saves?|stores?|loads?|limits?|caps?|omits?|resets?|only|otherwise|without|not|no longer|at least|at most|no more than|no less than|greater than|less than|strictly|exactly|minimum|maximum|inclusive|exclusive|idempotent|immutable|optional|required|case[- ]sensitive)\b"#).unwrap()
});
pub static GUARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:if|unless|match|while|where|and|filter|case|when|guard|else|except|catch|switch|elif|until|require|contains|isEmpty|isPresent|is_some|is_none|startsWith|endsWith|any|all|some|every|instanceof|matches|assert)\b|&&|\|\||==|!=|>=|<="#).unwrap()
});
pub static EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:return|raise|throw|Err|Ok|Some|None|break|continue|yield|push|insert|remove|delete|save|set|clear|append|add|broadcast|new|put|write|update|send|emit|publish|notify|persist|store|drop|discard|pop|flush|close|abort|cancel|rollback|commit|retry|sleep|wait|sort|replace|trim|strip|reset|panic|bail|exit)\b|=>|\.\w+\s*\("#).unwrap()
});
pub static ASSERT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:assert\w*|verify|expect\w*|andExpect|isEqualTo|isTrue|isFalse|isNull|isNotNull|fail|should|raises|isEmpty|isNotEmpty|isNotEqualTo|isInstanceOf|hasSize|containsExactly|toEqual|toBe|toThrow|toContain|toHaveLength|matches|check|ensure)\b"#).unwrap()
});
pub static SETUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:let|new|final|Some|None|const|var|given|setup|fixture|mock|patch|with|await|arrange|beforeEach|prepare|create|build)\b|\.\w+\s*\(|\w+:\s+|\w+\s*="#).unwrap()
});
pub static EXIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:return|raise|throw|yield|break|continue|Err|Ok|abort|exit|panic|bail|unreachable|unimplemented|reject|resolve|terminate|fatal)\b|=>"#).unwrap()
});
pub const FAMILIES: &[&str] = &[
    "allow allows permit permits accept accepts",
    "append add insert enqueue",
    "argument parameter param arg",
    "batch chunk pagesize",
    "cache cached memoize memoized",
    "cancel cancelled canceled abort terminate",
    "configuration config settings options",
    "count length size len",
    "create creates initialize init construct",
    "deduplicate dedup distinct unique uniqueness",
    "delay wait backoff sleep",
    "deserialize decode unmarshal",
    "directory folder dir",
    "disable disables disabled off",
    "discard drop evict eviction",
    "duplicate duplicates repeated",
    "enable enables enabled activate",
    "environment env environ getenv",
    "expiry expires expire expiration ttl lifetime",
    "fallback default defaults",
    "invalid malformed illegal",
    "limit maximum max cap ceiling",
    "minimum min floor",
    "normalize canonicalize normalization",
    "nullable null none nil",
    "optional nonmandatory",
    "order sort sorted ordering",
    "persist persists save saves store writes",
    "publish notify broadcast emit dispatch",
    "read load retrieve fetch lookup",
    "reject rejects deny denies disallow refuse refuses",
    "remove removes delete deletes purge erase",
    "required mandatory requires",
    "retain retains keep keeps preserve preserves",
    "retry retries reattempt attempts",
    "revert rollback undo",
    "serialize encode marshal",
    "shutdown stop close dispose",
    "skip skips ignore ignores omit bypass",
    "throw throws raise raises exception error",
    "timeout deadline timelimit",
    "trim strip whitespace",
    "validate verify check ensure",
];
pub const STRONG: &[&str] = &[
    "always",
    "at least",
    "at most",
    "cannot",
    "exactly",
    "exclusive",
    "idempotent",
    "if and only if",
    "immutable",
    "inclusive",
    "must",
    "mustn't",
    "never",
    "no less than",
    "no more than",
    "only",
    "only if",
    "only when",
    "strictly",
    "unless",
];
