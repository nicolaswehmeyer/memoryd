//! Turns text into what the index stores and queries into what the index is asked.
//!
//! An index entry can only be removed by repeating it exactly. The store therefore records the [`fingerprint`] of the
//! analysis that wrote its index, and builds the index again when it meets another one.

mod compound;
mod dates;
mod detect;
mod fold;
mod language;
mod query;
mod spoken;
mod token;
mod typed;

pub(crate) use compound::{Side, is_long};
pub(crate) use dates::{date, day_of, days_meant};
pub(crate) use detect::{Choice, Tongue, Tongues, Written, asked_in};
pub use language::Language;
pub(crate) use query::{Form, Matching, Term, Variant, WordRange, content_words, query_terms};
pub(crate) use spoken::{Spoken, spoken};
#[cfg(test)]
pub(crate) use token::JOINERS;
pub(crate) use typed::{Start, Typed, index_spelled, index_title};

use std::collections::BTreeSet;
use std::sync::LazyLock;

use fold::fold;
use token::{TokenKind, identifier_parts, identifiers, tokens};

/// Raise this with every change to this module that changes what is written to the index.
const VERSION: u32 = 5;

/// Words with the endings the stemmers treat, to notice when a stemmer changes its rules.
const STEMMED: &str = "retrying payments nationality happily organisations houses \
    Häuser Verkäufe Möglichkeiten freundlicher verkaufte chansons nouvelles heureusement mangeaient \
    ciudades rápidamente hablábamos corações felizmente falavam bellissime velocemente parlavano \
    huizen vriendelijkheid husene kærligheden vennlighetene flickorna möjligheter";

/// Identifies the analysis: the version above, the Unicode tables this build was made with, and the stems it gives.
pub(crate) fn fingerprint() -> &'static str {
    static FINGERPRINT: LazyLock<String> = LazyLock::new(|| {
        let stems: Vec<_> = Language::ALL
            .iter()
            .map(|language| stems_of(STEMMED, &[*language]))
            .collect();
        format!(
            "{VERSION} {:?} {:?} {:016x}",
            char::UNICODE_VERSION,
            unicode_normalization::UNICODE_VERSION,
            crate::passage::hash(&stems.join("\n"))
        )
    });
    &FINGERPRINT
}

/// The words of a text as the index stores them: folded, stemmed, separated by spaces.
pub(crate) fn index_words(text: &str, written: Written) -> String {
    let mut out = String::with_capacity(text.len());
    written.parts(text, |part, tongue| push_words(&mut out, part, tongue));
    out
}

fn push_words(out: &mut String, text: &str, tongue: Tongue) {
    for token in tokens(text) {
        match token.kind {
            TokenKind::Plain => match tongue.language() {
                Some(language) => push_tagged(out, tongue, &language.stem(&token.text)),
                None => push_tagged(out, tongue, &token.text),
            },
            TokenKind::Code => push(out, &token.text),
            TokenKind::Cjk => push_pairs(out, &token.text),
        }
    }
}

fn push_pairs(out: &mut String, run: &str) {
    for pair in pairs(run) {
        push(out, pair);
    }
    // The last character starts no pair, so it is added to be found on its own.
    if let Some((last, _)) = run.char_indices().next_back() {
        push(out, &run[last..]);
    }
}

/// The words of a passage. Those of a turn, which has a time in milliseconds, are followed by the dates that it means by
/// words such as `last week`.
pub(crate) fn index_body(text: &str, time: Option<i64>, written: Written) -> String {
    let mut words = index_words(text, written);
    if let Some(today) = time.and_then(date) {
        let mut dates = BTreeSet::new();
        written.parts(text, |part, tongue| {
            let languages: Vec<_> = tongue.language().into_iter().collect();
            let spoken = spoken(&name_words(part), &languages, today);
            let named = dates::written(&spoken, &languages).into_iter();
            dates.extend(named.map(|date| (date, tongue)));
        });
        for (date, tongue) in dates {
            push_words(&mut words, &date, tongue);
        }
    }
    words
}

/// The long words of some texts under their starts and their ends, where they are in a language that writes compounds as one
/// word.
pub(crate) fn index_compounds<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    written: Written,
) -> String {
    let mut out = String::new();
    if !written.all.iter().any(Tongue::joins_words) {
        return out;
    }
    for text in texts {
        written.parts(text, |part, tongue| {
            let Some(language) = tongue.language().filter(|language| language.joins_words()) else {
                return;
            };
            if detect::is_rather_english(part, tongue) {
                return;
            }
            for token in tokens(part) {
                if token.kind == TokenKind::Plain {
                    compound::entries(&token.text, language, |entry| push(&mut out, entry));
                }
            }
        });
    }
    out
}

/// The identifiers of some texts as the index stores them.
pub(crate) fn index_identifiers<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for (_, identifier) in texts.into_iter().flat_map(identifiers) {
        push(&mut out, &fold(identifier));
        for part in identifier_parts(identifier) {
            push(&mut out, &fold(part));
        }
    }
    out
}

/// The words and the identifiers of hints, which have one column for both.
pub(crate) fn index_hints<'a>(
    hints: impl IntoIterator<Item = &'a str> + Clone,
    written: Written,
) -> String {
    let mut out = String::new();
    for hint in hints.clone() {
        push(&mut out, &index_words(hint, written));
    }
    push(&mut out, &index_identifiers(hints));
    out.trim().to_owned()
}

/// A word of a text in the form entity names are compared in, with its byte range in the original.
#[derive(Debug)]
pub(crate) struct NameWord {
    pub(crate) text: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// The words of a text for linking names: folded but not stemmed. Every character of a script without spaces is a word
/// of its own, so that a name is found inside a run.
pub(crate) fn name_words(text: &str) -> Vec<NameWord> {
    let mut words = Vec::new();
    for token in tokens(text) {
        if token.kind == TokenKind::Cjk {
            for (offset, c) in text[token.start..token.end].char_indices() {
                let start = token.start + offset;
                let end = start + c.len_utf8();
                words.push(NameWord {
                    text: fold(&text[start..end]).into_owned(),
                    start,
                    end,
                });
            }
        } else {
            words.push(NameWord {
                text: token.text.into_owned(),
                start: token.start,
                end: token.end,
            });
        }
    }
    words
}

/// The form of a name under which it is looked up; empty when the name has no letters or digits.
pub(crate) fn normalize_name(name: &str) -> String {
    let words: Vec<_> = name_words(name).into_iter().map(|word| word.text).collect();
    words.join(" ")
}

pub(crate) fn is_stop_word(word: &str, languages: &[Language]) -> bool {
    languages.iter().any(|language| language.is_stop_word(word))
}

/// The words of a text in every form that they have in one of some languages, to compare it with another one. The index has
/// [tags](Tongue::tag) besides.
pub(crate) fn stems_of(text: &str, languages: &[Language]) -> String {
    let mut out = String::with_capacity(text.len());
    for token in tokens(text) {
        match token.kind {
            TokenKind::Plain => stems(&token.text, languages, |stem| push(&mut out, stem)),
            TokenKind::Code => push(&mut out, &token.text),
            TokenKind::Cjk => push_pairs(&mut out, &token.text),
        }
    }
    out
}

/// Calls `each` with every distinct stem of a word, or with the word itself without a language.
fn stems(word: &str, languages: &[Language], mut each: impl FnMut(&str)) {
    if languages.is_empty() {
        return each(word);
    }
    for (index, language) in languages.iter().enumerate() {
        let stem = language.stem(word);
        let mut earlier = languages[..index].iter();
        if earlier.all(|other| other.stem(word) != stem) {
            each(&stem);
        }
    }
}

/// Every two neighbouring characters of a run.
fn pairs(run: &str) -> impl Iterator<Item = &str> {
    let starts = run.char_indices().map(|(at, _)| at);
    // The end of a pair is where the character after next starts.
    let ends = run
        .char_indices()
        .map(|(at, _)| at)
        .chain([run.len()])
        .skip(2);
    starts.zip(ends).map(|(start, end)| &run[start..end])
}

fn push(out: &mut String, word: &str) {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(word);
}

fn push_tagged(out: &mut String, tongue: Tongue, word: &str) {
    push(out, tongue.tag());
    out.push_str(word);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str, languages: &[Language]) -> Written {
        let nothing_before = || Ok::<_, std::convert::Infallible>(None);
        let choice = Choice::new(languages);
        choice.written(&[text], nothing_before).unwrap()
    }

    fn words(text: &str) -> String {
        index_words(text, written(text, &[Language::Automatic]))
    }

    #[test]
    fn words_are_stemmed_but_names_and_codes_are_not() {
        assert_eq!(
            words("Retrying payments with parseConfigs in v2s"),
            "retri payment with parseconfigs in v2s"
        );
        assert_eq!(
            words("Der Vertrag mit parseConfigs in v2s"),
            "de~der de~vertrag de~mit parseconfigs de~in v2s"
        );
    }

    #[test]
    fn every_sentence_has_the_stems_of_its_language() {
        let text =
            "The houses in the bay are for sale. Die Häuser in der Bucht sind nicht zu haben.";
        let words = words(text);
        assert!(words.starts_with("the hous in the bay"), "{words}");
        assert!(words.contains(" de~haus de~in de~der "), "{words}");
        assert_eq!(index_words("Retries", written("", &[])), "=retries");
    }

    /// When this fails, the analysis has changed: raise [`VERSION`] if the change is in this crate, then update the
    /// expected value. Existing stores build their index again.
    #[test]
    fn the_analysis_is_the_one_stores_were_written_with() {
        let (_, stems) = fingerprint().rsplit_once(' ').unwrap();
        assert_eq!((VERSION, stems), (5, "d64c59481b6e4305"));
    }

    #[test]
    fn only_text_that_joins_its_words_has_their_parts() {
        const BOTH: &[Language] = &[Language::English, Language::German];
        const DE: &[Language] = &[Language::German];
        const AUTO: &[Language] = &[Language::Automatic];
        let german = "Der Mietvertrag ist da";
        let english = "The cardboard box is in the attic";
        let parts = "de~~~mietvertrag de~~gartrevteim";
        for (text, languages, expected) in [
            (german, DE, parts),
            (german, BOTH, parts),
            (german, AUTO, parts),
            (german, &[Language::English][..], ""),
            (english, DE, ""),
            (english, BOTH, ""),
            (english, AUTO, ""),
            // Nothing tells what this is, and it could be English.
            ("Mietvertrag", BOTH, ""),
            ("Mietvertrag", DE, parts),
        ] {
            let found = index_compounds([text], written(text, languages));
            assert_eq!(found, expected, "{text} {languages:?}");
        }
    }

    #[test]
    fn cjk_is_indexed_as_pairs_and_a_last_character() {
        assert_eq!(words("東京都"), "東京 京都 都");
        assert_eq!(words("東"), "東");
    }

    #[test]
    fn identifiers_stay_whole() {
        assert_eq!(
            index_identifiers(["see src/net/Retry.rs", "parseConfig E0502"]),
            "src/net/retry.rs retry.rs parseconfig parse config e0502"
        );
    }

    #[test]
    fn names_compare_without_case_accents_and_punctuation() {
        assert_eq!(normalize_name("  O'Néill, Tess "), "o neill tess");
        assert_eq!(normalize_name("東京"), "東 京");
        assert_eq!(normalize_name("🦀"), "");
    }
}
