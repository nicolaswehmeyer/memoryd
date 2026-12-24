use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, LazyLock};

use regex::{Captures, Regex};
use serde_json::Value;

use crate::{Error, Result};

/// Why a [`Redactor`] could not do its work. Arrives at the caller as [`Error::Redaction`](crate::Error::Redaction).
pub type RedactError = Box<dyn std::error::Error + Send + Sync>;

/// Changes text before it is stored.
///
/// Called for titles, document and turn text, `meta`, entity names, aliases and attributes, and literal objects of
/// observations. Ids, collections, roles, authors, relation names and the keys inside `meta` and `attrs` are not passed
/// through. It should be idempotent: importing an export runs it again.
///
/// An error rejects the whole write, so nothing is stored that was not looked at.
///
/// It runs before the write begins, so it can read from the store and write to it, but not close it. What it writes is passed
/// to it as well.
///
/// Implemented for closures that return a `String`, or a `Result` when they can fail:
///
/// ```
/// use memoryd::Options;
///
/// let options = Options::with_redactor(|text: &str| text.replace("Project Heron", "[project]"));
/// let strict = Options::with_redactor(|text: &str| {
///     if text.contains("CONFIDENTIAL") { Err("confidential text") } else { Ok(text.to_owned()) }
/// });
/// # let _ = (options, strict);
/// ```
pub trait Redactor: Send + Sync {
    /// Returns the text to store in place of `text`.
    fn redact<'a>(&self, text: &'a str) -> Result<Cow<'a, str>, RedactError>;
}

impl<F, R> Redactor for F
where
    F: Fn(&str) -> R + Send + Sync,
    R: Redacted,
{
    fn redact<'a>(&self, text: &'a str) -> Result<Cow<'a, str>, RedactError> {
        self(text).into_result().map(Cow::Owned)
    }
}

/// What a closure used as a [`Redactor`] may return: a `String`, or a `Result` of one.
pub trait Redacted {
    /// The text or the reason why there is none.
    fn into_result(self) -> Result<String, RedactError>;
}

impl Redacted for String {
    fn into_result(self) -> Result<String, RedactError> {
        Ok(self)
    }
}

impl<E: Into<RedactError>> Redacted for Result<String, E> {
    fn into_result(self) -> Result<String, RedactError> {
        self.map_err(Into::into)
    }
}

/// Which redaction runs before storage.
#[derive(Clone, Default)]
#[non_exhaustive]
pub enum Redaction {
    /// Replaces what has the format of a secret. It recognises formats, not secrets: a plain password in a sentence
    /// passes. Covered are:
    ///
    /// - private key blocks (`-----BEGIN … PRIVATE KEY-----` with key material after it; the bare line stays),
    /// - JSON Web Tokens that do not follow a letter or digit directly,
    /// - keys with the prefixes of OpenAI and Anthropic (`sk-`) and Slack (`xoxb-`, …) that contain a digit, and of
    ///   Stripe (`sk_live_`, `rk_test_`, …), GitHub (`ghp_`, `github_pat_`, …), GitLab (`glpat-`), AWS access key ids
    ///   (`AKIA`, `ASIA`), Google (`AIza`), npm (`npm_`) and Hugging Face (`hf_`), also inside a word,
    /// - `Bearer` tokens of 16 characters or more that contain a digit, and `Authorization: Basic` credentials,
    /// - user and password in URLs, also when the password contains `:`, `@` or `/`,
    /// - values of 16 characters or more that contain a digit after a name such as `api_key`, `access_token`,
    ///   `client_secret` or `aws_secret_access_key` and `=` or `:`, which includes query strings.
    ///
    /// Not covered are passwords after a word such as `password:`, tokens without a known prefix or name, and a name
    /// and its value that are a key and a value in `meta` or `attrs`, because every string is looked at on its own.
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
    fn apply<'a>(&self, text: &'a str) -> Result<Cow<'a, str>> {
        match self {
            Self::Default => Ok(redact_secrets(text)),
            Self::Off => Ok(Cow::Borrowed(text)),
            Self::Custom(redactor) => redactor.redact(text).map_err(Error::Redaction),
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

    pub(crate) fn text<'t>(&mut self, text: &'t str) -> Result<Cow<'t, str>> {
        let redacted = self.redaction.apply(text)?;
        if redacted != text {
            self.changed += 1;
        }
        Ok(redacted)
    }

    pub(crate) fn optional<'t>(&mut self, text: Option<&'t str>) -> Result<Option<Cow<'t, str>>> {
        text.map(|text| self.text(text)).transpose()
    }

    /// Redacts every string in a JSON value; object keys are left alone.
    pub(crate) fn json(&mut self, value: &Value) -> Result<Value> {
        Ok(match value {
            Value::String(text) => Value::String(self.text(text)?.into_owned()),
            Value::Array(items) => items
                .iter()
                .map(|item| self.json(item))
                .collect::<Result<_>>()?,
            Value::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), self.json(value)?)))
                    .collect::<Result<_>>()?,
            ),
            other => other.clone(),
        })
    }
}

struct Rule {
    pattern: &'static str,
    replacement: &'static str,
    /// Only matches with a digit count. Random tokens of this length practically always have one, and words joined by
    /// hyphens do not.
    needs_digit: bool,
}

/// What may stand between the lines of a key block: line breaks, also escaped ones, and what quotes and indents them.
macro_rules! line_break {
    () => {
        r#"(?:\s|\\[nrt]|[\\>|"',+])+"#
    };
}

/// Key blocks and tokens come first so that the later patterns do not cut into them.
const RULES: &[Rule] = &[
    Rule {
        // Key material is a run of base64 without spaces. Without it the line is only a mention, and the text after it
        // must stay. A short last line belongs to the block only when the end line follows.
        pattern: concat!(
            "-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----",
            "(?:",
            line_break!(),
            r"[A-Za-z][A-Za-z-]*: [^\r\n\\]*)*",
            "(?:",
            line_break!(),
            "[A-Za-z0-9+/]{16,}={0,2})+",
            "(?:(?:",
            line_break!(),
            "[A-Za-z0-9+/=]{1,15})*",
            line_break!(),
            "-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----)?",
        ),
        replacement: "[redacted:private-key]",
        needs_digit: false,
    },
    Rule {
        pattern: r"(^|[^A-Za-z0-9])eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*",
        replacement: "${1}[redacted:jwt]",
        needs_digit: false,
    },
    Rule {
        pattern: concat!(
            "(?:sk-[A-Za-z0-9_-]*?[A-Za-z0-9]{16,}[A-Za-z0-9_-]*",
            "|xox[abeoprs]-[A-Za-z0-9-]{10,})",
        ),
        replacement: "[redacted:key]",
        needs_digit: true,
    },
    Rule {
        pattern: concat!(
            "(?:[srp]k_(?:live|test)_[A-Za-z0-9]{16,}",
            "|gh[pousr]_[A-Za-z0-9]{36,}",
            "|github_pat_[A-Za-z0-9_]{22,}",
            "|glpat-[A-Za-z0-9_-]{20,}",
            "|(?:AKIA|ASIA)[A-Z0-9]{16,}",
            "|AIza[A-Za-z0-9_-]{35}",
            "|npm_[A-Za-z0-9]{36}",
            "|hf_[A-Za-z0-9]{30,})",
        ),
        replacement: "[redacted:key]",
        needs_digit: false,
    },
    Rule {
        pattern: r#"(?i)\b(bearer[\s:=]+["']?)[A-Za-z0-9._~+/-]{16,}=*"#,
        replacement: "${1}[redacted:token]",
        needs_digit: true,
    },
    Rule {
        pattern: r#"(?i)\b(authorization["']?\s*[:=]\s*["']?basic\s+)[A-Za-z0-9+/_-]{8,}={0,2}"#,
        replacement: "${1}[redacted:credentials]",
        needs_digit: false,
    },
    Rule {
        // Up to the last `@` before the path, because an unescaped password may contain one.
        pattern: r#"\b([A-Za-z][A-Za-z0-9+.-]*://)[^\s/:@\["'<>]*:[^\s/?#"'<>]+@"#,
        replacement: "${1}[redacted:credentials]@",
        needs_digit: false,
    },
    Rule {
        // A password with an unescaped slash. What follows the colon must not be a port, or a path with an `@` would
        // look the same.
        pattern: concat!(
            r#"\b([A-Za-z][A-Za-z0-9+.-]*://)[^\s/:@\["'<>]*:"#,
            r#"(?:[^\s/?#"'<>]*[^\s/?#"'<>0-9][^\s/?#"'<>]*|[0-9]{6,})/[^\s?#"'<>]*@"#,
        ),
        replacement: "${1}[redacted:credentials]@",
        needs_digit: false,
    },
    Rule {
        pattern: concat!(
            r"(?i)((?:api[_-]?key|(?:access|auth|refresh|id|session|api)[_-]?token",
            r"|client[_-]?secret|secret[_-]?key|secret[_-]?access[_-]?key)",
            r#"["']?\s*[:=]\s*["']?)[A-Za-z0-9_+/~-]{16,}={0,2}"#,
        ),
        replacement: "${1}[redacted:secret]",
        needs_digit: true,
    },
];

// The patterns are constants and `every_rule_compiles` builds each of them, so none is ever skipped here.
static COMPILED: LazyLock<Vec<(Regex, &'static Rule)>> = LazyLock::new(|| {
    RULES
        .iter()
        .filter_map(|rule| Some((Regex::new(rule.pattern).ok()?, rule)))
        .collect()
});

fn redact_secrets(text: &str) -> Cow<'_, str> {
    let mut result = Cow::Borrowed(text);
    for (pattern, rule) in COMPILED.iter() {
        let counts = |found: &str| !rule.needs_digit || found.bytes().any(|b| b.is_ascii_digit());
        // `replace_all` returns an owned text even if every match is kept, which would count as a change.
        if !pattern
            .find_iter(&result)
            .any(|found| counts(found.as_str()))
        {
            continue;
        }
        let replaced = pattern.replace_all(&result, |captures: &Captures<'_>| {
            let mut out = String::new();
            if counts(&captures[0]) {
                captures.expand(rule.replacement, &mut out);
            } else {
                out.push_str(&captures[0]);
            }
            out
        });
        result = Cow::Owned(replaced.into_owned());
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
    fn a_mention_of_a_key_block_does_not_swallow_the_text_after_it() {
        let begin = format!("-----BEGIN {} KEY-----", "RSA PRIVATE");
        let end = format!("-----END {} KEY-----", "RSA PRIVATE");
        let mention = format!("The file starts with {begin} and ends with {end}. Budget is 4000.");
        assert_eq!(redact_secrets(&mention), mention);

        let line = "QUJD".repeat(16);
        for block in [
            // Cut off, with escaped line breaks as in JSON, with headers, as quoted lines of source code.
            format!("{begin}\n{line}\n{line}"),
            format!("{begin}\\n{line}\\nQw==\\n{end}"),
            format!(
                "{begin}\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,AB12\n\n{line}\nQw==\n{end}"
            ),
            format!("{begin}\\n\" +\n  \"{line}\\n\" +\n  \"{end}"),
        ] {
            let text = format!("{mention}\n{block}\nThe release moves to Thursday.");
            assert_eq!(
                redact_secrets(&text),
                format!("{mention}\n[redacted:private-key]\nThe release moves to Thursday.")
            );
        }
    }

    #[test]
    fn a_key_is_found_inside_a_word() {
        for secret in &secrets()[..3] {
            for before in ["OPENAI_", "token", "x="] {
                let redacted = redact_secrets(&format!("{before}{secret}")).into_owned();
                assert_eq!(redacted, format!("{before}[redacted:key]"));
            }
        }
        let jwt = &secrets()[3];
        assert_eq!(
            redact_secrets(&format!("SESSION_{jwt}")),
            "SESSION_[redacted:jwt]"
        );
    }

    #[test]
    fn credentials_are_found_in_every_covered_notation() {
        let value = "a1B2".repeat(8);
        for (text, expected) in [
            (
                "postgres://app:p@ss:w0rd@db.internal/main".to_owned(),
                "postgres://[redacted:credentials]@db.internal/main".to_owned(),
            ),
            (
                "postgres://app:pa/ss@db.internal/main".into(),
                "postgres://[redacted:credentials]@db.internal/main".into(),
            ),
            (
                "redis://:hunter2@cache:6379/0".into(),
                "redis://[redacted:credentials]@cache:6379/0".into(),
            ),
            (
                r#"{"db":"postgres://a:b@c/d","mail":"mira@example.org"}"#.into(),
                r#"{"db":"postgres://[redacted:credentials]@c/d","mail":"mira@example.org"}"#
                    .into(),
            ),
            (
                "Authorization: Basic YXBwOmh1bnRlcjI=".into(),
                "Authorization: Basic [redacted:credentials]".into(),
            ),
            (
                format!("Authorization: Bearer: {value}"),
                "Authorization: Bearer: [redacted:token]".into(),
            ),
            (
                format!("https://api.example.org/v1?api_key={value}&page=2"),
                "https://api.example.org/v1?api_key=[redacted:secret]&page=2".into(),
            ),
            (
                format!("aws_secret_access_key = {}/{}+", &value[..19], &value[..19]),
                "aws_secret_access_key = [redacted:secret]".into(),
            ),
            (
                format!(r#""client_secret": "{value}""#),
                r#""client_secret": "[redacted:secret]""#.into(),
            ),
        ] {
            let redacted = redact_secrets(&text).into_owned();
            assert_eq!(redacted, expected);
            assert_eq!(redact_secrets(&redacted), redacted, "not idempotent");
        }
    }

    #[test]
    fn ordinary_text_is_borrowed() {
        for text in [
            "the bearer of this letter",
            "https://example.org:8080/a@b",
            "http://[::1]:8080/a@b",
            "task-list and risk-based",
            "a sk-learn-pipeline-for-beginners and risk-misunderstandings",
            "The api_key: see the page about configuration-management",
            "ssh://git@example.org:22/team/project",
        ] {
            assert!(matches!(redact_secrets(text), Cow::Borrowed(_)), "{text}");
        }
    }
}
