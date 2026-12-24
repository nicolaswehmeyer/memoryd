use std::borrow::Cow;

use unicode_normalization::char::is_combining_mark;

use super::fold::{fold, is_cjk};

/// Characters that hold an identifier together. The FTS5 tokenizer of the schema lists the same characters in
/// `tokenchars`; a test compares the two.
pub(crate) const JOINERS: &str = r"_-./\:@#+~$%=&";

/// Longer words are cut. Nobody types them; they are encoded data that would bloat the index.
const MAX_WORD_CHARS: usize = 64;
/// Longer identifiers are left out of the `exact` column.
const MAX_IDENTIFIER_CHARS: usize = 128;

/// A unit of the text index: a folded run of letters and digits with its byte range in the original text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) text: Cow<'a, str>,
    pub(crate) kind: TokenKind,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TokenKind {
    /// An ordinary word.
    Plain,
    /// A word with digits or inner capitals. It is a name or a code and must not be stemmed.
    Code,
    /// A run of a script without spaces.
    Cjk,
}

/// Splits text into words. Everything but letters, digits and their marks separates.
pub(crate) fn tokens(text: &str) -> impl Iterator<Item = Token<'_>> {
    runs(text, |c| c.is_alphanumeric() || is_combining_mark(c)).flat_map(|(start, word)| {
        split_by_script(word).map(move |(offset, part, cjk)| {
            let kind = if cjk {
                TokenKind::Cjk
            } else if part.chars().any(char::is_numeric) || has_inner_capital(part) {
                TokenKind::Code
            } else {
                TokenKind::Plain
            };
            let text = fold(part);
            Token {
                // A CJK run can be a whole sentence; it is indexed in pairs and needs no limit.
                text: if cjk {
                    text
                } else {
                    truncate(text, MAX_WORD_CHARS)
                },
                kind,
                start: start + offset,
                end: start + offset + part.len(),
            }
        })
    })
}

/// Identifiers as typed, unsplit, with their offset: paths, symbols, version numbers, error codes.
pub(crate) fn identifiers(text: &str) -> impl Iterator<Item = (usize, &str)> {
    runs(text, |c| {
        c.is_alphanumeric() || is_combining_mark(c) || JOINERS.contains(c)
    })
    .map(|(start, chunk)| {
        let trimmed = trim(chunk);
        let leading = chunk.find(trimmed).unwrap_or(0);
        (start + leading, trimmed)
    })
    .filter(|(_, chunk)| is_identifier(chunk) && chunk.chars().count() <= MAX_IDENTIFIER_CHARS)
}

/// The parts under which an identifier is found besides its full form: the segments of a path that are identifiers
/// themselves, and the words of a camel case name.
pub(crate) fn identifier_parts(identifier: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = identifier
        .split(['/', '\\', ':'])
        .map(trim)
        .filter(|segment| segment.len() < identifier.len() && is_identifier(segment))
        .collect();
    for word in identifier.split(|c: char| !c.is_alphanumeric()) {
        if has_inner_capital(word) {
            parts.extend(camel_words(word));
        }
    }
    parts
}

fn runs(text: &str, belongs: impl Fn(char) -> bool) -> impl Iterator<Item = (usize, &str)> {
    let mut rest = text;
    let mut offset = 0;
    std::iter::from_fn(move || {
        let start = rest.find(&belongs)?;
        let run = &rest[start..];
        let len = run.find(|c| !belongs(c)).unwrap_or(run.len());
        let found = (offset + start, &run[..len]);
        offset += start + len;
        rest = &run[len..];
        Some(found)
    })
}

/// Splits a run of letters where CJK begins or ends. Yields offset, part and whether it is CJK.
fn split_by_script(word: &str) -> impl Iterator<Item = (usize, &str, bool)> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        let rest = &word[offset..];
        let cjk = is_cjk(rest.chars().next()?);
        // A mark belongs to the letter before it, whatever its own script.
        let len = rest
            .find(|c| !is_combining_mark(c) && is_cjk(c) != cjk)
            .filter(|len| *len > 0)
            .unwrap_or(rest.len());
        let part = (offset, &rest[..len], cjk);
        offset += len;
        Some(part)
    })
}

/// Drops punctuation around an identifier but keeps a closing `+` or `#`, as in C++ and C#.
fn trim(chunk: &str) -> &str {
    chunk
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim_end_matches(|c: char| {
            !c.is_alphanumeric() && !is_combining_mark(c) && !matches!(c, '+' | '#')
        })
}

fn is_identifier(chunk: &str) -> bool {
    let has_digit = chunk.chars().any(char::is_numeric);
    let has_letter = chunk.chars().any(char::is_alphabetic);
    // `long-term` is two words, `RFC-7231` is a name.
    let joined = chunk.chars().any(|c| JOINERS.contains(c) && c != '-');
    joined
        || (has_digit && (has_letter || chunk.contains('-')))
        || chunk
            .split(|c: char| !c.is_alphanumeric())
            .any(has_inner_capital)
}

fn has_inner_capital(word: &str) -> bool {
    word.chars()
        .zip(word.chars().skip(1))
        .any(|(a, b)| a.is_lowercase() && b.is_uppercase())
}

fn camel_words(word: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = 0;
    let mut previous_lower = false;
    for (at, c) in word.char_indices() {
        if previous_lower && c.is_uppercase() {
            words.push(&word[start..at]);
            start = at;
        }
        previous_lower = c.is_lowercase();
    }
    words.push(&word[start..]);
    words
}

fn truncate(text: Cow<'_, str>, max: usize) -> Cow<'_, str> {
    let Some((end, _)) = text.char_indices().nth(max) else {
        return text;
    };
    match text {
        Cow::Borrowed(text) => Cow::Borrowed(&text[..end]),
        Cow::Owned(mut text) => {
            text.truncate(end);
            Cow::Owned(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        tokens(text).map(|token| token.text.into_owned()).collect()
    }

    #[test]
    fn words_split_at_punctuation_and_script() {
        assert_eq!(
            words("Mira's plan: parse_config()"),
            ["mira", "s", "plan", "parse", "config"]
        );
        assert_eq!(words("Rust言語2026"), ["rust", "言語", "2026"]);
        assert_eq!(words("🦀 … —"), Vec::<String>::new());
        assert_eq!(words(&"x".repeat(5000)), ["x".repeat(MAX_WORD_CHARS)]);
    }

    #[test]
    fn offsets_point_into_the_original_text() {
        let text = "Ünïcode ﬁx 東京!";
        for token in tokens(text) {
            assert_eq!(fold(&text[token.start..token.end]), token.text);
        }
    }

    #[test]
    fn identifiers_are_recognised_by_shape() {
        let text = "Call parse_config() from src/net/retry.rs, see E0502 and v1.4.2; C++ or C#. A long-term plan.";
        let found: Vec<_> = identifiers(text)
            .map(|(start, identifier)| {
                assert!(text[start..].starts_with(identifier));
                identifier
            })
            .collect();
        assert_eq!(
            found,
            [
                "parse_config",
                "src/net/retry.rs",
                "E0502",
                "v1.4.2",
                "C++",
                "C#"
            ]
        );
    }

    #[test]
    fn identifiers_are_found_by_their_parts() {
        assert_eq!(identifier_parts("src/net/retry.rs"), ["retry.rs"]);
        assert_eq!(identifier_parts("parseConfig"), ["parse", "Config"]);
        // Its words are in the body column already.
        assert_eq!(identifier_parts("parse_config"), Vec::<&str>::new());
    }
}
