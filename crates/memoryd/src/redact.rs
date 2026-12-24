use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::Value;

/// Changes text before it is stored.
///
/// Called for titles, document and turn text, `meta`, entity names, aliases and attributes, and literal objects of
/// observations. Ids, collections, roles, authors and relation names are not passed through. It should be idempotent:
/// importing an export runs it again.
///
/// Implemented for closures:
///
/// ```
/// use std::borrow::Cow;
/// use memoryd::Options;
///
/// let options = Options::with_redactor(|text: &str| text.replace("Project Heron", "[project]"));
/// ```
pub trait Redactor: Send + Sync {
    /// Returns the text to store in place of `text`.
    fn redact<'a>(&self, text: &'a str) -> Cow<'a, str>;
}

impl<F> Redactor for F
where
    F: Fn(&str) -> String + Send + Sync,
{
    fn redact<'a>(&self, text: &'a str) -> Cow<'a, str> {
        Cow::Owned(self(text))
    }
}

/// Which redaction runs before storage.
#[derive(Clone, Default)]
pub enum Redaction {
    /// Common secret formats: provider key prefixes, private key blocks, JSON Web Tokens, bearer tokens and credentials
    /// in URLs. It recognises formats, not secrets: a plain password in a sentence passes.
    #[default]
    Default,
    /// Text is stored as given.
    Off,
    /// The caller's hook, in place of the default.
    Custom(Arc<dyn Redactor>),
}

impl fmt::Debug for Redaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Default => "Default",
            Self::Off => "Off",
            Self::Custom(_) => "Custom(..)",
        })
    }
}

impl Redaction {
    fn apply<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self {
            Self::Default => redact_secrets(text),
            Self::Off => Cow::Borrowed(text),
            Self::Custom(redactor) => redactor.redact(text),
        }
    }
}

/// Applies the redaction during one write and counts the texts it changed.
pub(crate) struct RedactionPass<'a> {
    redaction: &'a Redaction,
    pub(crate) changed: usize,
}

impl<'a> RedactionPass<'a> {
    pub(crate) fn new(redaction: &'a Redaction) -> Self {
        Self {
            redaction,
            changed: 0,
        }
    }

    pub(crate) fn text<'t>(&mut self, text: &'t str) -> Cow<'t, str> {
        let redacted = self.redaction.apply(text);
        if redacted != text {
            self.changed += 1;
        }
        redacted
    }

    pub(crate) fn optional<'t>(&mut self, text: Option<&'t str>) -> Option<Cow<'t, str>> {
        text.map(|text| self.text(text))
    }

    /// Redacts every string in a JSON value; object keys are left alone.
    pub(crate) fn json(&mut self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.text(text).into_owned()),
            Value::Array(items) => items.iter().map(|item| self.json(item)).collect(),
            Value::Object(fields) => fields
                .iter()
                .map(|(key, value)| (key.clone(), self.json(value)))
                .collect(),
            other => other.clone(),
        }
    }
}

/// Pattern and replacement. Private key blocks and tokens come first so that a URL or bearer pattern does not cut into
/// them.
const RULES: &[(&str, &str)] = &[
    (
        r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----|\z)",
        "[redacted:private-key]",
    ),
    (
        r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*",
        "[redacted:jwt]",
    ),
    (
        concat!(
            r"\b(?:sk-[A-Za-z0-9_-]{20,}",
            r"|[srp]k_(?:live|test)_[A-Za-z0-9]{16,}",
            r"|gh[pousr]_[A-Za-z0-9]{36,}",
            r"|github_pat_[A-Za-z0-9_]{22,}",
            r"|glpat-[A-Za-z0-9_-]{20,}",
            r"|xox[abeoprs]-[A-Za-z0-9-]{10,}",
            r"|(?:AKIA|ASIA)[A-Z0-9]{16}\b",
            r"|AIza[A-Za-z0-9_-]{35}",
            r"|npm_[A-Za-z0-9]{36}",
            r"|hf_[A-Za-z0-9]{30,})",
        ),
        "[redacted:key]",
    ),
    (
        r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/-]{16,}=*",
        "$1 [redacted:token]",
    ),
    (
        r"\b([A-Za-z][A-Za-z0-9+.-]*://)[^\s/:@]*:[^\s/@]+@",
        "$1[redacted:credentials]@",
    ),
];

// The patterns are constants and `every_rule_compiles` builds each of them, so none is ever skipped here.
static COMPILED: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    RULES
        .iter()
        .filter_map(|(pattern, replacement)| Some((Regex::new(pattern).ok()?, *replacement)))
        .collect()
});

fn redact_secrets(text: &str) -> Cow<'_, str> {
    let mut result = Cow::Borrowed(text);
    for (pattern, replacement) in COMPILED.iter() {
        if let Cow::Owned(replaced) = pattern.replace_all(&result, *replacement) {
            result = Cow::Owned(replaced);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_compiles() {
        assert_eq!(COMPILED.len(), RULES.len());
    }

    // Tokens are assembled at run time so that secret scanners do not flag this file.
    fn secrets() -> Vec<String> {
        vec![
            format!("sk-{}", "a1B2".repeat(8)),
            format!("ghp_{}", "a1B2".repeat(9)),
            format!("AKIA{}", "ABCD".repeat(4)),
            format!("eyJ{}.{}.{}", "abcd1234", "efgh5678", "sig"),
            format!(
                "-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----",
                "QUJD".repeat(20)
            ),
        ]
    }

    #[test]
    fn known_formats_are_replaced_and_the_rest_is_kept() {
        for secret in secrets() {
            let text = format!("before {secret} after");
            let redacted = redact_secrets(&text);
            assert!(!redacted.contains(&secret), "{redacted}");
            assert!(redacted.starts_with("before [redacted:"), "{redacted}");
            assert!(redacted.ends_with(" after"), "{redacted}");
            assert_eq!(redact_secrets(&redacted), redacted, "not idempotent");
        }
    }

    #[test]
    fn bearer_tokens_and_url_credentials_keep_their_context() {
        assert_eq!(
            redact_secrets("Authorization: Bearer abcdef0123456789abcdef"),
            "Authorization: Bearer [redacted:token]"
        );
        assert_eq!(
            redact_secrets("postgres://app:hunter2@db.internal/main"),
            "postgres://[redacted:credentials]@db.internal/main"
        );
    }

    #[test]
    fn ordinary_text_is_borrowed() {
        for text in [
            "the bearer of this letter",
            "https://example.org:8080/a@b",
            "task-list and risk-based",
        ] {
            assert!(matches!(redact_secrets(text), Cow::Borrowed(_)), "{text}");
        }
    }
}
