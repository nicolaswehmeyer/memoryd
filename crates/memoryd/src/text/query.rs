use super::fold::fold;
use super::token::{TokenKind, identifiers, tokens};
use super::{Language, is_stop_word, pairs, stems};

/// Distinct terms looked at before the rarest are chosen. Bounds the work for a pasted page.
const MAX_ANALYSED_TERMS: usize = 48;

/// A CJK run up to this length is searched as one phrase. A longer one is likely a clause, which no text repeats
/// literally, so each of its character pairs is a term.
const MAX_CJK_PHRASE_CHARS: usize = 4;

/// One thing a query looks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Term {
    /// FTS5 expressions, each a single phrase, any of which is a match. More than one when the stems of a word differ
    /// between the languages of the store.
    pub(crate) variants: Vec<String>,
}

/// The distinct terms of a query in the order they appear. Stop words are left out unless there is nothing else.
pub(crate) fn query_terms(
    text: &str,
    languages: &[Language],
    min_prefix_chars: usize,
) -> Vec<Term> {
    let mut terms = Vec::new();
    let mut stop_words = Vec::new();

    let identifiers: Vec<_> = identifiers(text).collect();
    for (_, identifier) in &identifiers {
        add(&mut terms, vec![quote(&fold(identifier), false)]);
    }
    for token in tokens(text) {
        match token.kind {
            TokenKind::Plain => {
                let mut variants = Vec::new();
                stems(&token.text, languages, |stem| {
                    variants.push(quote(stem, stem.chars().count() >= min_prefix_chars));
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
                    && identifiers.iter().any(|(start, identifier)| {
                        (*start..start + identifier.len()).contains(&token.start)
                    });
                if !is_fragment {
                    add(&mut terms, vec![quote(&token.text, false)]);
                }
            }
            TokenKind::Cjk => {
                let pairs: Vec<_> = pairs(&token.text).collect();
                if pairs.is_empty() {
                    add(&mut terms, vec![quote(&token.text, true)]);
                } else if pairs.len() < MAX_CJK_PHRASE_CHARS {
                    add(&mut terms, vec![quote(&pairs.join(" "), false)]);
                } else {
                    for pair in pairs {
                        add(&mut terms, vec![quote(pair, false)]);
                    }
                }
            }
        }
    }
    if terms.is_empty() { stop_words } else { terms }
}

fn add(terms: &mut Vec<Term>, variants: Vec<String>) {
    let term = Term { variants };
    if terms.len() < MAX_ANALYSED_TERMS && !terms.contains(&term) {
        terms.push(term);
    }
}

/// An FTS5 string. Quoting it is what keeps user text from being read as query syntax.
fn quote(words: &str, prefix: bool) -> String {
    let escaped = words.replace('"', "\"\"");
    if prefix {
        format!("\"{escaped}\" *")
    } else {
        format!("\"{escaped}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(text: &str) -> Vec<String> {
        query_terms(text, &[Language::English], 4)
            .into_iter()
            .map(|term| term.variants.join(" | "))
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
