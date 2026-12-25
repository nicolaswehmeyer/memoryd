use std::ops::Range;

use super::compound::{self, Side};
use super::fold::{fold, other_spelling};
use super::token::{TokenKind, identifiers as identifiers_of, tokens};
use super::{Language, is_stop_word, joining, pairs, stems};

/// Distinct terms looked at before the rarest are chosen. Bounds the work for a pasted page.
const MAX_ANALYSED_TERMS: usize = 48;

/// Looking a word up in the index takes as long as reading this many mentions that stand next to each other.
const MENTIONS_PER_LOOKUP: i64 = 40;

/// A CJK run up to this length is searched as one phrase. A longer one is likely a clause, which no text repeats
/// literally, so each of its character pairs is a term.
const MAX_CJK_PHRASE_CHARS: usize = 4;

/// Which words count as those of a query.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Matching {
    /// Characters from which on a stem also finds longer words that start with it.
    pub(crate) min_prefix_chars: Option<usize>,
    /// Characters from which on a word is found as a part of a compound.
    pub(crate) min_part_chars: Option<usize>,
}

/// One thing a query looks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Term {
    /// Any of these is a match. More than one when the stems of a word differ between the languages of the store.
    pub(crate) variants: Vec<Variant>,
    /// Where it can be in a compound. Which compounds there are is for the store to say, see [`Variant::Entries`].
    pub(crate) sides: Vec<Side>,
    /// When it can be a compound itself: its two words, for every place where it may be joined, the likeliest first. A
    /// passage has the term when it has both.
    pub(crate) splits: Vec<[Variant; 2]>,
}

/// One way to find a term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    /// A word, or a phrase of words separated by spaces, as the index has it.
    Words { words: String, reach: Reach },
    /// The entries of compounds that the term is a part of, in their order.
    Entries {
        entries: Vec<String>,
        /// The sum of the passages that each of them has.
        passages: i64,
        /// The same with those between them that are no compounds of the term.
        looked_at: i64,
    },
}

/// How a passage has a term, from the least on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Form {
    /// As a longer word that starts like it.
    Longer,
    /// As a part of a compound, or as the two words that it is made of.
    Part,
    Same,
}

impl Term {
    /// Its words as the index has them.
    pub(crate) fn words(&self) -> impl Iterator<Item = &str> {
        self.variants.iter().filter_map(|variant| match variant {
            Variant::Words { words, .. } => Some(words.as_str()),
            Variant::Entries { .. } => None,
        })
    }

    /// The number of ways to find it.
    pub(crate) fn alternatives(&self) -> usize {
        let ways = |variant: &Variant| match variant {
            Variant::Words { .. } => 1,
            Variant::Entries { entries, .. } => entries.len(),
        };
        self.variants.iter().map(ways).sum::<usize>() + self.splits.len()
    }
}

/// Words of the index, by their bytes.
pub(crate) enum WordRange<'a> {
    Each(&'a [String]),
    /// Those of a list, in its order, which make up most of what is between the first and the last of them.
    Among(&'a [String]),
    /// Those from the first to the last, both included.
    From {
        first: &'a str,
        last: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Exactly these words.
    Whole,
    /// Also longer words that start with this stem, which counts less.
    Stem,
    /// A single character of a script without spaces. The index has it as the start of a pair.
    Character,
}

impl Variant {
    pub(crate) fn whole(words: impl Into<String>) -> Self {
        Self::Words {
            words: words.into(),
            reach: Reach::Whole,
        }
    }

    /// Its word, or `None` for a phrase or for entries.
    pub(crate) fn word(&self) -> Option<&str> {
        match self {
            Self::Words { words, .. } if !words.contains(' ') => Some(words),
            _ => None,
        }
    }

    /// The FTS5 expression for everything this variant finds.
    pub(crate) fn expression(&self) -> String {
        match self {
            Self::Words { words, reach } => match reach {
                Reach::Whole => quote(words),
                Reach::Stem | Reach::Character => format!("{} *", quote(words)),
            },
            Self::Entries { entries, .. } => {
                let entries: Vec<_> = entries.iter().map(|entry| quote(entry)).collect();
                format!("({})", entries.join(" OR "))
            }
        }
    }

    /// The FTS5 expression for the phrase itself, without longer words.
    pub(crate) fn whole_expression(&self) -> String {
        match self {
            Self::Words { words, .. } => quote(words),
            Self::Entries { .. } => self.expression(),
        }
    }

    /// The words of the index it finds. `None` when that is not known here: for a phrase, and outside of ASCII, because
    /// the tokenizer of FTS5 splits some words where this crate does not, for example at the vowel signs of Hindi.
    pub(crate) fn range(&self) -> Option<WordRange<'_>> {
        match self {
            // They were read from the index.
            Self::Entries {
                entries, looked_at, ..
            } => Some(if *looked_at < entries.len() as i64 * MENTIONS_PER_LOOKUP {
                WordRange::Among(entries)
            } else {
                WordRange::Each(entries)
            }),
            Self::Words { words, .. } if !words.is_ascii() || words.contains(' ') => None,
            Self::Words {
                words,
                reach: Reach::Whole,
            } => Some(WordRange::Each(std::slice::from_ref(words))),
            Self::Words { words, .. } => Some(WordRange::From {
                first: words,
                last: format!("{words}{}", char::MAX),
            }),
        }
    }

    /// Whether it also finds longer words that count less.
    pub(crate) fn finds_longer(&self) -> bool {
        matches!(
            self,
            Self::Words {
                reach: Reach::Stem,
                ..
            }
        )
    }

    /// What a word that it finds is to the one that was asked for.
    pub(crate) fn form(&self, word: &str) -> Form {
        match self {
            Self::Words {
                words,
                reach: Reach::Stem,
            } if word != words => Form::Longer,
            Self::Words { .. } => Form::Same,
            Self::Entries { .. } => Form::Part,
        }
    }
}

/// The distinct terms of a query in the order they appear. Stop words are left out unless there is nothing else.
pub(crate) fn query_terms(text: &str, languages: &[Language], matching: Matching) -> Vec<Term> {
    let joining = joining(languages);
    let mut terms = Vec::new();
    let mut stop_words = Vec::new();

    let mut identifiers: Vec<_> = Vec::new();
    for (start, identifier) in identifiers_of(text) {
        add(&mut terms, vec![Variant::whole(fold(identifier))]);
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
                let is_long = |word: &str, min: Option<usize>| {
                    min.is_some_and(|min| word.chars().count() >= min)
                };
                let mut variants = Vec::new();
                let mut add_stems = |word: &str| {
                    stems(word, languages, |stem| {
                        let is_long = is_long(stem, matching.min_prefix_chars);
                        let variant = Variant::Words {
                            words: stem.to_owned(),
                            reach: if is_long { Reach::Stem } else { Reach::Whole },
                        };
                        if !variants.contains(&variant) {
                            variants.push(variant);
                        }
                    });
                };
                add_stems(&token.text);
                if languages.contains(&Language::German)
                    && let Some(other) = other_spelling(&text[token.start..token.end], &token.text)
                {
                    add_stems(&other);
                }
                if is_stop_word(&token.text, languages) {
                    add(&mut stop_words, variants);
                    continue;
                }
                let mut term = Term {
                    variants,
                    ..Term::default()
                };
                if let Some(min) = matching.min_part_chars
                    && !joining.is_empty()
                {
                    term.sides = compound::sides(&token.text, min, &joining);
                    let splits = compound::splits(&token.text, min, &joining).into_iter();
                    term.splits = splits.map(|split| split.map(Variant::whole)).collect();
                }
                add_term(&mut terms, term);
            }
            TokenKind::Code => {
                // The `v1` of `v1.4.2` or the day of a date says nothing once the whole is a term.
                let is_fragment = token.text.chars().filter(|c| c.is_numeric()).count() < 3
                    && identifiers
                        .peek()
                        .is_some_and(|identifier| identifier.contains(&token.start));
                if !is_fragment {
                    add(&mut terms, vec![Variant::whole(token.text)]);
                }
            }
            TokenKind::Cjk => {
                let pairs: Vec<_> = pairs(&token.text).collect();
                if pairs.is_empty() {
                    add(
                        &mut terms,
                        vec![Variant::Words {
                            words: token.text.into_owned(),
                            reach: Reach::Character,
                        }],
                    );
                } else if pairs.len() < MAX_CJK_PHRASE_CHARS {
                    add(&mut terms, vec![Variant::whole(pairs.join(" "))]);
                } else {
                    for pair in pairs {
                        add(&mut terms, vec![Variant::whole(pair)]);
                    }
                }
            }
        }
    }
    if terms.is_empty() { stop_words } else { terms }
}

fn add(terms: &mut Vec<Term>, variants: Vec<Variant>) {
    let term = Term {
        variants,
        ..Term::default()
    };
    add_term(terms, term);
}

fn add_term(terms: &mut Vec<Term>, term: Term) {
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

    fn matching(min_prefix_chars: Option<usize>) -> Matching {
        Matching {
            min_prefix_chars,
            min_part_chars: Some(4),
        }
    }

    fn terms(text: &str) -> Vec<String> {
        query_terms(text, &[Language::English], matching(Some(4)))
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
        let terms = query_terms(
            "retries of a character 京",
            &[Language::English],
            matching(None),
        );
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
