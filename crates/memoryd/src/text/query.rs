use std::ops::Range;

use super::fold::fold;
use super::token::{TokenKind, identifiers as identifiers_of, tokens};
use super::{Language, is_stop_word, pairs, stems};

/// Distinct terms looked at before the rarest are chosen. Bounds the work for a pasted page.
const MAX_ANALYSED_TERMS: usize = 48;

/// A CJK run up to this length is searched as one phrase. A longer one is likely a clause, which no text repeats
/// literally, so each of its character pairs is a term.
const MAX_CJK_PHRASE_CHARS: usize = 4;

/// One thing a query looks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Term {
    /// Any of these is a match. More than one when the stems of a word differ between the languages of the store.
    pub(crate) variants: Vec<Variant>,
}

/// A word, or a phrase of words separated by spaces, as the index has it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Variant {
    words: String,
    reach: Reach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// Exactly these words.
    Whole,
    /// Also longer words that start with this stem, which counts less.
    Stem,
    /// A single character of a script without spaces. The index has it as the start of a pair.
    Character,
}

impl Variant {
    /// The FTS5 expression for everything this variant finds.
    pub(crate) fn expression(&self) -> String {
        match self.reach {
            Reach::Whole => quote(&self.words),
            Reach::Stem | Reach::Character => format!("{} *", quote(&self.words)),
        }
    }

    /// The FTS5 expression for the matches that count in full, when that is not all of them.
    pub(crate) fn exact_expression(&self) -> Option<String> {
        (self.reach == Reach::Stem).then(|| quote(&self.words))
    }

    /// Whether it finds an indexed word.
    pub(crate) fn finds(&self, word: &str) -> bool {
        match self.reach {
            Reach::Whole => word == self.words,
            Reach::Stem | Reach::Character => word.starts_with(&self.words),
        }
    }
}

/// The distinct terms of a query in the order they appear. Stop words are left out unless there is nothing else.
pub(crate) fn query_terms(
    text: &str,
    languages: &[Language],
    min_prefix_chars: Option<usize>,
) -> Vec<Term> {
    let whole = |words: &str| Variant {
        words: words.to_owned(),
        reach: Reach::Whole,
    };
    let mut terms = Vec::new();
    let mut stop_words = Vec::new();

    let mut identifiers: Vec<_> = Vec::new();
    for (start, identifier) in identifiers_of(text) {
        add(&mut terms, vec![whole(&fold(identifier))]);
        identifiers.push(start..start + identifier.len());
    }
    // Both lists are in the order of the text, so one pass over the identifiers is enough.
    let mut identifiers = identifiers.into_iter().peekable();
    for token in tokens(text) {
        if terms.len() == MAX_ANALYSED_TERMS {
            break;
        }
        while identifiers
            .next_if(|identifier| identifier.end <= token.start)
            .is_some()
        {}
        match token.kind {
            TokenKind::Plain => {
                let mut variants = Vec::new();
                stems(&token.text, languages, |stem| {
                    let is_long = min_prefix_chars.is_some_and(|min| stem.chars().count() >= min);
                    variants.push(Variant {
                        words: stem.to_owned(),
                        reach: if is_long { Reach::Stem } else { Reach::Whole },
                    });
                });
                if is_stop_word(&token.text, languages) {
                    add(&mut stop_words, variants);
                } else {
                    add(&mut terms, variants);
                }
            }
            TokenKind::Code => {
                // The `v1` of `v1.4.2` or the day of a date says nothing once the whole is a term.
                let is_fragment = token.text.chars().filter(|c| c.is_numeric()).count() < 3
                    && identifiers
                        .peek()
                        .is_some_and(|identifier| identifier.contains(&token.start));
                if !is_fragment {
                    add(&mut terms, vec![whole(&token.text)]);
                }
            }
            TokenKind::Cjk => {
                let pairs: Vec<_> = pairs(&token.text).collect();
                if pairs.is_empty() {
                    add(
                        &mut terms,
                        vec![Variant {
                            words: token.text.into_owned(),
                            reach: Reach::Character,
                        }],
                    );
                } else if pairs.len() < MAX_CJK_PHRASE_CHARS {
                    add(&mut terms, vec![whole(&pairs.join(" "))]);
                } else {
                    for pair in pairs {
                        add(&mut terms, vec![whole(pair)]);
                    }
                }
            }
        }
    }
    if terms.is_empty() { stop_words } else { terms }
}

fn add(terms: &mut Vec<Term>, variants: Vec<Variant>) {
    let term = Term { variants };
    if terms.len() < MAX_ANALYSED_TERMS && !terms.contains(&term) {
        terms.push(term);
    }
}

/// An FTS5 string. Quoting it is what keeps user text from being read as query syntax.
fn quote(words: &str) -> String {
    format!("\"{}\"", words.replace('"', "\"\""))
}

/// The words of a query that say something besides the names in it: neither stop words nor inside one of `names`, which
/// are byte ranges. Each comes with its stems.
pub(crate) fn content_words(
    text: &str,
    languages: &[Language],
    names: &[Range<usize>],
) -> Vec<Vec<String>> {
    tokens(text)
        .filter(|token| !names.iter().any(|name| name.contains(&token.start)))
        .filter(|token| !is_stop_word(&token.text, languages))
        .take(MAX_ANALYSED_TERMS)
        .map(|token| match token.kind {
            TokenKind::Plain => {
                let mut found = Vec::new();
                stems(&token.text, languages, |stem| found.push(stem.to_owned()));
                found
            }
            TokenKind::Code => vec![token.text.into_owned()],
            TokenKind::Cjk => pairs(&token.text).map(str::to_owned).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(text: &str) -> Vec<String> {
        query_terms(text, &[Language::English], Some(4))
            .iter()
            .map(|term| {
                let variants: Vec<_> = term.variants.iter().map(Variant::expression).collect();
                variants.join(" | ")
            })
            .collect()
    }

    #[test]
    fn stop_words_go_unless_nothing_else_is_left() {
        assert_eq!(
            terms("What did we decide about the retries?"),
            [r#""decid" *"#, r#""retri" *"#]
        );
        assert_eq!(
            terms("to be or not to be"),
            [r#""to""#, r#""be""#, r#""or""#, r#""not""#]
        );
    }

    #[test]
    fn short_stems_match_whole_words_only() {
        assert_eq!(terms("cars"), [r#""car""#]);
    }

    #[test]
    fn prefixes_can_be_turned_off() {
        let terms = query_terms("retries of a character 京", &[Language::English], None);
        let found: Vec<_> = terms
            .iter()
            .flat_map(|term| term.variants.iter().map(Variant::expression))
            .collect();
        assert_eq!(found, [r#""retri""#, r#""charact""#, r#""京" *"#]);
    }

    #[test]
    fn content_is_what_is_left_without_names_and_stop_words() {
        let names: Vec<_> = std::iter::once(8..12).collect();
        let words = |text: &str| content_words(text, &[Language::English], &names);
        assert_eq!(words("What is Mira up to?"), Vec::<Vec<String>>::new());
        assert_eq!(words("What is Mira reviewing?"), [["review"]]);
    }

    #[test]
    fn identifiers_are_searched_whole_and_by_their_words() {
        assert_eq!(
            terms("parse_config"),
            [r#""parse_config""#, r#""pars" *"#, r#""config" *"#]
        );
        assert_eq!(terms("E0502"), [r#""e0502""#]);
        assert_eq!(terms("v1.4.2"), [r#""v1.4.2""#]);
        assert_eq!(
            terms("RFC-7231"),
            [r#""rfc-7231""#, r#""rfc""#, r#""7231""#]
        );
        assert_eq!(
            terms("parse_config 42"),
            [
                r#""parse_config""#,
                r#""pars" *"#,
                r#""config" *"#,
                r#""42""#
            ]
        );
    }

    #[test]
    fn query_syntax_is_text() {
        assert_eq!(
            terms(r#"title:"a" OR b* NEAR(c)"#),
            [r#""titl" *"#, r#""b""#, r#""near" *"#, r#""c""#]
        );
        assert_eq!(terms("\"*()"), Vec::<String>::new());
    }

    #[test]
    fn cjk_is_a_phrase_of_pairs() {
        assert_eq!(terms("東京都"), [r#""東京 京都""#]);
        assert_eq!(terms("京"), [r#""京" *"#]);
        assert_eq!(terms("京都の天気").len(), 4);
    }

    #[test]
    fn a_pasted_page_stays_bounded() {
        let page: String = (0..5000).map(|n| format!("word{n} ")).collect();
        assert_eq!(terms(&page).len(), MAX_ANALYSED_TERMS);
    }
}
