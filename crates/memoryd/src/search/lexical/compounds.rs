//! Which compounds of the store a word is a part of, and which words of the store a compound is made of.

use std::collections::HashMap;

use super::{Shelf, postings};
use crate::db::vocabulary;
use crate::text::{Side, Term, Variant};
use crate::{Language, Result, Tuning};

/// Entries looked at for one side of a word. Bounds the work for a word that very many others start or end with.
const MOST_ENTRIES: u32 = 500;

/// Compares the terms of a query with the words of the stores.
pub(super) struct Compounds<'a> {
    shelves: &'a [Shelf<'a>],
    languages: &'a [Language],
    min_part_chars: usize,
    /// Whether what was looked up is a word.
    known: HashMap<String, bool>,
}

impl<'a> Compounds<'a> {
    /// `None` when a store has no language that writes compounds as one word, or they are turned off. The words of the
    /// query are known words too: who asks for the `Konzert` at `Weihnachten` means the `Weihnachtskonzert`.
    pub(super) fn new(
        shelves: &'a [Shelf<'a>],
        languages: &'a [Language],
        tuning: &Tuning,
        terms: &[Term],
    ) -> Option<Self> {
        let min_part_chars = tuning.min_part_chars?;
        let has_any = terms
            .iter()
            .any(|term| !term.sides.is_empty() || !term.splits.is_empty());
        let words = terms.iter().flat_map(Term::words);
        has_any.then(|| Self {
            shelves,
            languages,
            min_part_chars,
            known: words.map(|word| (word.to_owned(), true)).collect(),
        })
    }

    /// Lets a term find the compounds that it is a part of, if their other part is a word of the stores too, and keeps the
    /// likeliest way to take it apart itself for which there is a passage with both words.
    pub(super) fn settle(&mut self, term: &mut Term) -> Result<()> {
        for side in std::mem::take(&mut term.sides) {
            let (entries, passages) = self.entries(&side)?;
            if !entries.is_empty() {
                term.variants.push(Variant::Entries { entries, passages });
            }
        }
        for split in std::mem::take(&mut term.splits) {
            for shelf in self.shelves {
                if postings::has_both(shelf.connection, &split)? {
                    term.splits.push(split);
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// The compounds with a word at one side, and the sum of the passages that each of them has.
    fn entries(&mut self, side: &Side) -> Result<(Vec<String>, i64)> {
        let last = format!("{}{}", side.entry, char::MAX);
        let (mut entries, mut passages) = (Vec::new(), 0);
        for shelf in self.shelves {
            for (entry, count) in
                vocabulary::words(shelf.connection, &side.entry, &last, MOST_ENTRIES)?
            {
                let is_new = !entries.contains(&entry);
                if is_new && !self.is_compound(side, &entry)? {
                    continue;
                }
                passages += count;
                if is_new {
                    entries.push(entry);
                }
            }
        }
        Ok((entries, passages))
    }

    fn is_compound(&mut self, side: &Side, entry: &str) -> Result<bool> {
        for word in side.rest(entry, self.min_part_chars, self.languages) {
            if self.is_known(word)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn is_known(&mut self, word: String) -> Result<bool> {
        if let Some(known) = self.known.get(&word) {
            return Ok(*known);
        }
        let mut is_known = false;
        for shelf in self.shelves {
            is_known = is_known || postings::has(shelf.connection, &word)?;
        }
        self.known.insert(word, is_known);
        Ok(is_known)
    }
}
