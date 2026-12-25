//! Compounds, for languages that write them as one word: `Mietvertrag` is about a `Vertrag` and about a `Miete`.
//!
//! No dictionary says where such a word is joined, and the index cannot be asked for the end of a word. So a long word
//! is indexed a second time with its letters reversed, which makes the search for an end one for a beginning. Where a
//! compound of the query is joined is found by trying: at a place where the store has both sides.

use super::Language;

/// In front of a reversed word, so that it is never taken for one that reads like it. The tokenizer keeps it, and no
/// word has it.
pub(super) const REVERSED: char = '~';
/// A shorter word has no two parts worth telling apart.
const MIN_COMPOUND_CHARS: usize = 9;
/// Letters that can stand between two parts, as in `Arbeit-s-zimmer`, and the ending the first one can lose.
const LINKS: [&str; 6] = ["", "s", "es", "n", "en", "er"];

/// Whether a word is long enough to be a compound.
pub(super) fn is_long(word: &str) -> bool {
    word.chars().nth(MIN_COMPOUND_CHARS - 1).is_some()
}

/// The entry of a word under its end, and the query for one: the start of such an entry.
pub(super) fn reversed(stem: &str) -> String {
    std::iter::once(REVERSED)
        .chain(stem.chars().rev())
        .collect()
}

/// The form of a word at the start of a compound: without the `e` or `en` of `Miete` and `Zeiten`, which often go.
pub(super) fn first_part(word: &str) -> &str {
    word.strip_suffix("en")
        .or_else(|| word.strip_suffix('e'))
        .unwrap_or(word)
}

/// Every way to take a folded word apart with at least `min` characters on both sides: the first part, with and without
/// the letters that may join it, and the stem of the second.
pub(super) fn splits(word: &str, min: usize, languages: &[Language]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    if !is_long(word) {
        return found;
    }
    let languages = languages.iter().filter(|language| language.joins_words());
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
                if first.chars().count() >= min {
                    let split = (first.to_owned(), language.stem(second).into_owned());
                    if !found.contains(&split) {
                        found.push(split);
                    }
                }
            }
        }
    }
    // The most even one first. `Stein-geschirr` rather than `Steinge-schirr`.
    found.sort_by_key(|(first, second)| {
        std::cmp::Reverse(first.chars().count().min(second.chars().count()))
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compound_is_taken_apart_at_every_place() {
        let german = [Language::German];
        let has = |word, first: &str, second: &str| {
            splits(word, 4, &german).contains(&(first.to_owned(), second.to_owned()))
        };
        assert!(has("zahnkrone", "zahn", "kron"));
        assert!(has("arbeitszimmer", "arbeit", "zimm"));
        assert!(has("versicherungsvertrag", "versicherung", "vertrag"));
        assert!(splits("heizung", 4, &german).is_empty());
        assert!(splits("zahnkrone", 4, &[Language::English]).is_empty());
    }

    #[test]
    fn a_word_is_found_by_its_end() {
        assert!(reversed("mietvertrag").starts_with(&reversed("vertrag")));
        assert_eq!(first_part("miete"), "miet");
        assert_eq!(first_part("keller"), "keller");
    }
}
