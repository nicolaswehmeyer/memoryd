//! Turns text into what the index stores and queries into what the index is asked.
//!
//! An index entry can only be removed by repeating it exactly. The store therefore records the [`fingerprint`] of the
//! analysis that wrote its index, and builds the index again when it meets another one.

mod compound;
mod dates;
mod fold;
mod language;
mod query;
mod spoken;
mod token;

pub(crate) use compound::Side;
pub(crate) use dates::{date, day_of, days_meant};
pub use language::Language;
pub(crate) use query::{Form, Matching, Term, Variant, WordRange, content_words, query_terms};
pub(crate) use spoken::{Spoken, spoken};
#[cfg(test)]
pub(crate) use token::JOINERS;

use std::sync::LazyLock;

use fold::fold;
use token::{TokenKind, identifier_parts, identifiers, tokens};

/// Raise this with every change to this module that changes what is written to the index.
const VERSION: u32 = 4;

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
            .map(|language| index_words(STEMMED, &[*language]))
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
pub(crate) fn index_words(text: &str, languages: &[Language]) -> String {
    let mut out = String::with_capacity(text.len());
    for token in tokens(text) {
        match token.kind {
            TokenKind::Plain => stems(&token.text, languages, |stem| push(&mut out, stem)),
            TokenKind::Code => push(&mut out, &token.text),
            TokenKind::Cjk => {
                for pair in pairs(&token.text) {
                    push(&mut out, pair);
                }
                // The last character starts no pair, so it is added to be found on its own.
                if let Some((last, _)) = token.text.char_indices().next_back() {
                    push(&mut out, &token.text[last..]);
                }
            }
        }
    }
    out
}

/// The words of a passage. Those of a turn, which has a time in milliseconds, are followed by the dates that it means by
/// words such as `last week`.
pub(crate) fn index_body(text: &str, time: Option<i64>, languages: &[Language]) -> String {
    let mut words = index_words(text, languages);
    if let Some(today) = time.and_then(date) {
        for date in dates::written(&spoken(&name_words(text), languages, today), languages) {
            push(&mut words, &index_words(&date, languages));
        }
    }
    words
}

/// The long words of some texts under their starts and their ends, when the texts are in a language that writes compounds
/// as one word.
pub(crate) fn index_compounds<'a>(
    texts: impl IntoIterator<Item = &'a str> + Clone,
    languages: &[Language],
) -> String {
    let mut out = String::new();
    let joining = joining(languages);
    if joining.is_empty() || !joins_its_words(texts.clone(), languages) {
        return out;
    }
    for token in texts.into_iter().flat_map(tokens) {
        if token.kind == TokenKind::Plain {
            compound::entries(&token.text, &joining, |entry| push(&mut out, entry));
        }
    }
    out
}

/// Those of the languages that write compounds as one word.
pub(crate) fn joining(languages: &[Language]) -> Vec<Language> {
    let languages = languages.iter().copied();
    languages
        .filter(|language| language.joins_words())
        .collect()
}

/// Whether texts are in a language that writes compounds as one word, by the stop words that only such languages of the
/// store have and those that only the others have. English counts as one of the others even if the store does not have
/// it. Texts that do not tell are in such a language when the store has no other.
fn joins_its_words<'a>(texts: impl IntoIterator<Item = &'a str>, languages: &[Language]) -> bool {
    let (joining, mut others): (Vec<_>, Vec<_>) = languages
        .iter()
        .partition(|language| language.joins_words());
    let has_others = !others.is_empty();
    if !others.contains(&Language::English) {
        others.push(Language::English);
    }
    let (mut for_it, mut against) = (0, 0);
    for token in texts.into_iter().flat_map(tokens) {
        match (
            is_stop_word(&token.text, &joining),
            is_stop_word(&token.text, &others),
        ) {
            (true, false) => for_it += 1,
            (false, true) => against += 1,
            _ => {}
        }
    }
    for_it > against || (for_it == against && !has_others)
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

/// The words of some texts as they are written, for a search while somebody types. Folded, but not stemmed.
pub(crate) fn index_spelled<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for token in texts.into_iter().flat_map(tokens) {
        if token.kind == TokenKind::Cjk {
            for pair in pairs(&token.text) {
                push(&mut out, pair);
            }
            if let Some((last, _)) = token.text.char_indices().next_back() {
                push(&mut out, &token.text[last..]);
            }
        } else {
            push(&mut out, &token.text);
        }
    }
    out
}

/// The words of a query that is being typed, as [`index_spelled`] has their starts. A single letter at the end is left
/// out, because it says nothing yet, and so is anything beyond a dozen words.
pub(crate) fn spelled_words(text: &str) -> Vec<String> {
    const MOST: usize = 12;
    let mut words: Vec<String> = Vec::new();
    let mut ends_with_letter = false;
    for token in tokens(text) {
        let is_cjk = token.kind == TokenKind::Cjk;
        let is_single = token.text.chars().nth(1).is_none();
        ends_with_letter = is_single && !is_cjk;
        if is_cjk && !is_single {
            words.extend(pairs(&token.text).map(str::to_owned));
        } else {
            words.push(token.text.into_owned());
        }
    }
    if ends_with_letter {
        words.pop();
    }
    words.truncate(MOST);
    words
}

/// The words and the identifiers of hints, which have one column for both.
pub(crate) fn index_hints<'a>(
    hints: impl IntoIterator<Item = &'a str> + Clone,
    languages: &[Language],
) -> String {
    let mut out = String::new();
    for hint in hints.clone() {
        push(&mut out, &index_words(hint, languages));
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

/// Calls `each` with every distinct stem of a word, or with the word itself when the store has no languages.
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

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &[Language] = &[Language::English];

    #[test]
    fn words_are_stemmed_but_names_and_codes_are_not() {
        assert_eq!(
            index_words("Retrying payments with parseConfigs in v2s", EN),
            "retri payment with parseconfigs in v2s"
        );
    }

    #[test]
    fn several_languages_give_every_distinct_stem() {
        let stems = index_words("Häuser houses", &[Language::English, Language::German]);
        assert_eq!(stems, "hauser haus hous");
        assert_eq!(index_words("Retries", &[]), "retries");
    }

    /// When this fails, the analysis has changed: raise [`VERSION`] if the change is in this crate, then update the
    /// expected value. Existing stores build their index again.
    #[test]
    fn the_analysis_is_the_one_stores_were_written_with() {
        let (_, stems) = fingerprint().rsplit_once(' ').unwrap();
        assert_eq!((VERSION, stems), (4, "d64c59481b6e4305"));
    }

    #[test]
    fn only_text_that_joins_its_words_has_their_parts() {
        const BOTH: &[Language] = &[Language::English, Language::German];
        const DE: &[Language] = &[Language::German];
        let german = "Der Mietvertrag ist da";
        let english = "The cardboard box is in the attic";
        let parts = "~~mietvertrag ~gartrevteim";
        for (text, languages, expected) in [
            (german, DE, parts),
            (german, BOTH, parts),
            (german, EN, ""),
            (english, DE, ""),
            (english, BOTH, ""),
            // Nothing tells what this is, and it could be English.
            ("Mietvertrag", BOTH, ""),
            ("Mietvertrag", DE, parts),
        ] {
            assert_eq!(index_compounds([text], languages), expected, "{text}");
        }
    }

    #[test]
    fn cjk_is_indexed_as_pairs_and_a_last_character() {
        assert_eq!(index_words("東京都", EN), "東京 京都 都");
        assert_eq!(index_words("東", EN), "東");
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
