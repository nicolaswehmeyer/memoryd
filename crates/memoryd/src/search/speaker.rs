//! Whose words a question is about.
//!
//! In a conversation people mostly tell of themselves. When a question names one of those who speak, a turn of somebody
//! else that has the same words is more often about the wrong person than the answer.

use std::collections::{BTreeSet, HashSet};

use crate::text::{Tongues, asked_in, is_stop_word, name_words, stems_of};

/// The one author a query names.
pub(super) struct Speaker(String);

impl Speaker {
    /// `None` when the query names none of the authors or several. Part of a name is enough. One that is a stop word, such
    /// as the English `Will`, is not.
    pub(super) fn named<'a>(
        query: &str,
        authors: impl Iterator<Item = &'a str>,
        present: Tongues,
    ) -> Option<Self> {
        let asked = asked_in(query, present).languages();
        let languages = present.languages();
        let query = stems_of(query, &languages);
        let words: HashSet<&str> = query.split(' ').collect();
        let is_named = |author: &&str| {
            name_words(author)
                .iter()
                // A single letter is an initial, or a character of a script without spaces.
                .filter(|word| word.text.chars().nth(1).is_some())
                .filter(|word| !is_stop_word(&word.text, &asked))
                .any(|word| {
                    let stems = stems_of(&word.text, &languages);
                    stems.split(' ').any(|stem| words.contains(stem))
                })
        };
        let authors: BTreeSet<&str> = authors.collect();
        let mut named = authors.into_iter().filter(is_named);
        let first = named.next()?;
        named.next().is_none().then(|| Self(first.to_owned()))
    }

    /// Whether somebody else is the author. What has none is by nobody else.
    pub(super) fn is_other(&self, author: Option<&str>) -> bool {
        author.is_some_and(|author| author != self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;
    use crate::text::Tongue;

    #[test]
    fn a_query_is_about_the_only_author_it_names() {
        let named = |query: &str| {
            let authors = ["Mira Lindholm", "Bram", "Will", "J. Ott", "Mira Lindholm"];
            Speaker::named(
                query,
                authors.into_iter(),
                std::iter::once(Tongue::In(Language::English)).collect(),
            )
            .map(|found| found.0)
        };
        assert_eq!(named("What did Mira paint?").unwrap(), "Mira Lindholm");
        assert_eq!(named("what was lindholm's plan?").unwrap(), "Mira Lindholm");
        assert_eq!(named("Where is Bram's boat?").unwrap(), "Bram");
        assert_eq!(named("What did Mira tell Bram?"), None);
        assert_eq!(named("What will happen?"), None);
        assert_eq!(named("Did j win?"), None);
        assert_eq!(named(""), None);
    }

    #[test]
    fn what_has_no_author_is_by_nobody_else() {
        let speaker = Speaker("Bram".to_owned());
        assert!(speaker.is_other(Some("Mira")));
        assert!(!speaker.is_other(Some("Bram")));
        assert!(!speaker.is_other(None));
    }
}
