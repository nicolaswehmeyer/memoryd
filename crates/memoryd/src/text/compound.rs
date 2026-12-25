//! Compounds, for languages that write them as one word: `Mietvertrag` is about a `Vertrag` and about a `Miete`.
//!
//! No dictionary says what a compound is, and a word that ends like another one is mostly none of its compounds: there is
//! no `Tisch` in `automatisch`. So a compound counts only when the store knows both sides, the word that was asked for and
//! the [rest](Side::rest) as a word of its own.
//!
//! Every long word of a passage in such a language has two entries in the index, one that starts like it and one that
//! starts with its end. A word without them is never taken apart.

use super::{Language, is_stop_word, stems};

/// In front of the entries, so that they are never taken for a word that reads like them. The tokenizer keeps it, and no
/// word has it.
const FROM_END: &str = "~";
const FROM_START: &str = "~~";
/// A shorter word has no two parts worth telling apart.
const MIN_COMPOUND_CHARS: usize = 9;
/// Letters that can stand between two parts, as in `Arbeit-s-zimmer` and `Hund-e-hütte`, and the ending the first one can
/// lose.
const LINKS: [&str; 7] = ["", "s", "es", "n", "en", "er", "e"];

/// Whether a word is long enough to be a compound.
pub(crate) fn is_long(word: &str) -> bool {
    word.chars().nth(MIN_COMPOUND_CHARS - 1).is_some()
}

/// Calls `each` with the entries of a folded word: none when it is too short.
pub(super) fn entries(word: &str, languages: &[Language], mut each: impl FnMut(&str)) {
    if !is_long(word) {
        return;
    }
    each(&format!("{FROM_START}{word}"));
    each(&reversed(word));
    // A stemmer can take the end of a compound for an ending, as in `Hafenfest`, so both forms are there.
    stems(word, languages, |stem| {
        if stem != word {
            each(&reversed(stem));
        }
    });
}

fn reversed(stem: &str) -> String {
    let mut entry = FROM_END.to_owned();
    entry.extend(stem.chars().rev());
    entry
}

/// The start of the entries of the longer words that have a word at one of their sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Side {
    /// What these entries start with.
    pub(crate) entry: String,
}

impl Side {
    /// That of the longer words that start with a word.
    fn start(word: &str) -> Self {
        Self {
            entry: format!("{FROM_START}{word}"),
        }
    }

    /// That of the longer words that end with a word.
    pub(crate) fn end(word: &str) -> Self {
        Self {
            entry: reversed(word),
        }
    }

    /// No entry of this side comes after it.
    pub(crate) fn last(&self) -> String {
        format!("{}{}", self.entry, char::MAX)
    }

    /// The word that an entry stands for.
    pub(crate) fn word_of(entry: &str) -> String {
        match entry.strip_prefix(FROM_START) {
            Some(word) => word.to_owned(),
            None => entry.trim_start_matches(FROM_END).chars().rev().collect(),
        }
    }

    /// What an entry has besides the word of this side, in every form the index can have it: whole and as its stems, with
    /// and without the letters that may join it. Leaves out what is shorter than `min` characters and the words that go
    /// before anything, as in `Unternehmen`. Leaves out the stems of the longer word itself too, given all `languages` of
    /// the store and those that are `joining`: the `entsprech` of `entsprechende` says nothing about an `Ende`.
    pub(crate) fn rest(
        &self,
        entry: &str,
        min: usize,
        languages: &[Language],
        joining: &[Language],
    ) -> Vec<String> {
        let mut found = Vec::new();
        let Some(rest) = entry.strip_prefix(&self.entry) else {
            return found;
        };
        let is_start = self.entry.starts_with(FROM_START);
        let rest = if is_start {
            rest.to_owned()
        } else {
            rest.chars().rev().collect()
        };
        for link in LINKS {
            let part = if is_start {
                rest.strip_prefix(link)
            } else {
                rest.strip_suffix(link)
            };
            if let Some(part) = part.filter(|part| is_part(part, min, joining)) {
                push_forms(&mut found, part, joining);
            }
        }
        // Only what stands at the start of a word can be its stem.
        if !is_start && !found.is_empty() {
            stems(&Self::word_of(entry), languages, |stem| {
                found.retain(|form| form != stem)
            });
        }
        found
    }
}

fn is_part(word: &str, min: usize, languages: &[Language]) -> bool {
    word.chars().count() >= min && !is_stop_word(word, languages)
}

fn push_forms(found: &mut Vec<String>, word: &str, languages: &[Language]) {
    let mut push = |form: &str| {
        if !found.iter().any(|known| known == form) {
            found.push(form.to_owned());
        }
    };
    push(word);
    stems(word, languages, push);
}

/// Where a folded word of a query can be in a compound: at its start, and at its end as it is written and as its stems.
pub(super) fn sides(word: &str, min: usize, languages: &[Language]) -> Vec<Side> {
    let is_long_enough = |word: &str| word.chars().count() >= min;
    let mut sides = Vec::new();
    if !is_long_enough(word) {
        return sides;
    }
    let start = Some(first_part(word)).filter(|start| is_long_enough(start));
    let start = start.unwrap_or(word);
    sides.push(Side::start(start));
    let mut ends = Vec::new();
    push_forms(&mut ends, word, languages);
    let ends = ends.iter().filter(|end| is_long_enough(end));
    sides.extend(ends.map(|end| Side::end(end)));
    sides
}

/// The form of a word at the start of a compound: without the `e` or `en` of `Miete` and `Zeiten`, which often go.
fn first_part(word: &str) -> &str {
    word.strip_suffix("en")
        .or_else(|| word.strip_suffix('e'))
        .unwrap_or(word)
}

/// Every way to take a folded word of a query apart into two words, as their stems, the most even one first. Both have at
/// least `min` characters: a short stem such as the `alt` of `Alternative` stands for too many words.
pub(super) fn splits(word: &str, min: usize, languages: &[Language]) -> Vec<[String; 2]> {
    let mut found: Vec<[String; 2]> = Vec::new();
    if !is_long(word) {
        return found;
    }
    for language in languages {
        for (at, _) in word.char_indices().skip(min) {
            let (first, second) = word.split_at(at);
            if second.chars().count() < min {
                break;
            }
            for link in LINKS {
                let Some(first) = first.strip_suffix(link) else {
                    continue;
                };
                if [first, second]
                    .iter()
                    .any(|part| !is_part(part, min, languages))
                {
                    continue;
                }
                let split = [first, second].map(|part| language.stem(part).into_owned());
                let is_told = split.iter().all(|stem| stem.chars().count() >= min);
                if is_told && !found.contains(&split) {
                    found.push(split);
                }
            }
        }
    }
    // `Stein-geschirr` rather than `Steinge-schirr`.
    found.sort_by_key(|split| {
        let shorter = split.iter().map(|part| part.chars().count()).min();
        std::cmp::Reverse(shorter)
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const GERMAN: &[Language] = &[Language::German];

    #[test]
    fn a_compound_is_taken_apart_at_every_place() {
        let has = |word, first: &str, second: &str| {
            splits(word, 4, GERMAN).contains(&[first.to_owned(), second.to_owned()])
        };
        assert!(has("zahnkrone", "zahn", "kron"));
        assert!(has("arbeitszimmer", "arbeit", "zimm"));
        assert!(has("versicherungsvertrag", "versicher", "vertrag"));
        assert!(splits("heizung", 4, GERMAN).is_empty());
        assert!(!has("alternative", "alt", "nativ"));
        assert!(!has("unternehmen", "unter", "nehm"));
    }

    /// The rests of the compounds of `query` that `word` could be.
    fn rests(query: &str, word: &str) -> Vec<String> {
        let mut all = Vec::new();
        entries(word, GERMAN, |entry| {
            for side in sides(query, 4, GERMAN) {
                all.extend(side.rest(entry, 4, GERMAN, GERMAN));
            }
        });
        all
    }

    #[test]
    fn a_compound_has_a_rest_for_each_of_its_words() {
        let has = |query, word, rest: &str| rests(query, word).iter().any(|known| known == rest);
        assert!(has("miete", "mietvertrag", "vertrag"));
        assert!(has("vertrage", "mietvertrag", "miet"));
        assert!(has("vertrag", "mietvertrage", "miet"));
        assert!(has("arbeit", "arbeitszimmer", "zimm"));
        assert!(has("zimmer", "arbeitszimmer", "arbeit"));
        assert!(has("fest", "hafenfest", "haf"));
        assert!(has("hund", "hundehutte", "hutt"));
        // Neither a word itself, nor what it has in its middle, nor a word that goes before anything.
        assert!(rests("mietvertrag", "mietvertrag").is_empty());
        assert!(rests("vertrag", "mietvertragsende").is_empty());
        assert!(rests("nehmen", "unternehmen").is_empty());
        assert!(rests("ende", "entsprechende").is_empty());
        assert!(rests("vertrag", "vertrag").is_empty());
    }
}
