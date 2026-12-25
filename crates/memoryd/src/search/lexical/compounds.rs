//! Which compounds of the store a word is a part of, and which words of the store a compound is made of.
//!
//! The longer words that a word starts or ends stand next to each other in the index and are read in one go. Whether the
//! rest of each is a word too is looked up for all of them, of every word of the query, at once, in the table [`words`].

use std::collections::HashSet;

use super::{Shelf, postings};
use crate::db::{vocabulary, words};
use crate::text::{Side, Term, Variant, joining};
use crate::{Language, Result, Tuning};

/// Entries looked at for one side of a word. Bounds the work for a word that very many others start or end with.
const MOST_ENTRIES: u32 = 500;

/// Lets every term find the compounds that it is a part of, if their other part is a word of the stores or of the query too:
/// who asks for the `Konzert` at `Weihnachten` means the `Weihnachtskonzert`. Keeps the likeliest way to take a term apart
/// itself for which there is a passage with both words.
pub(super) fn settle(
    shelves: &[Shelf<'_>],
    languages: &[Language],
    tuning: &Tuning,
    terms: &mut [Term],
) -> Result<()> {
    let Some(min) = tuning.min_part_chars else {
        return Ok(());
    };
    let joining = joining(languages);
    let mut sides = Vec::new();
    for (index, term) in terms.iter_mut().enumerate() {
        for side in std::mem::take(&mut term.sides) {
            sides.push((index, candidates(shelves, &side, min, languages, &joining)?));
        }
    }
    let has_splits = terms.iter().any(|term| !term.splits.is_empty());
    if sides.iter().all(|(_, candidates)| candidates.is_empty()) && !has_splits {
        return Ok(());
    }

    let mut known: HashSet<String> = HashSet::new();
    for shelf in shelves {
        let candidates = sides.iter().flat_map(|(_, candidates)| candidates);
        let rests = candidates.flat_map(|found| found.rests.iter().map(String::as_str));
        let parts = terms.iter().flat_map(|term| term.splits.iter().flatten());
        let asked = rests.chain(parts.flat_map(Variant::word));
        known.extend(words::in_table(shelf.connection, asked)?);
    }
    // What is asked for in the index takes much longer, so only what decides something is.
    let undecided = |found: &&Candidate| !found.is_compound(&known);
    let rests = sides.iter().flat_map(|(_, candidates)| candidates);
    let rests = rests.filter(undecided).flat_map(|found| &found.rests);
    let parts = terms.iter().flat_map(|term| term.splits.iter().flatten());
    let more: HashSet<&str> = rests
        .map(String::as_str)
        .chain(parts.flat_map(Variant::word))
        .filter(|word| !known.contains(*word))
        .collect();
    let mut left_out = HashSet::new();
    for shelf in shelves {
        left_out.extend(words::left_out(shelf.connection, more.iter().copied())?);
    }
    known.extend(left_out);

    for term in terms.iter_mut() {
        keep_one_split(shelves, term, &known)?;
    }
    // Not before, because a passage has to have both words that a term is taken apart into.
    known.extend(terms.iter().flat_map(Term::words).map(str::to_owned));
    for (index, candidates) in sides {
        let looked_at = candidates.iter().map(|found| found.passages).sum();
        let (mut entries, mut passages) = (Vec::new(), 0);
        for found in candidates
            .into_iter()
            .filter(|found| found.is_compound(&known))
        {
            passages += found.passages;
            entries.push(found.entry);
        }
        if !entries.is_empty() {
            terms[index].variants.push(Variant::Entries {
                entries,
                passages,
                looked_at,
            });
        }
    }
    Ok(())
}

/// A longer word with the word of a side.
struct Candidate {
    entry: String,
    /// Every form of what it has besides.
    rests: Vec<String>,
    /// Those that have it, summed up over the stores.
    passages: i64,
}

impl Candidate {
    fn is_compound(&self, known: &HashSet<String>) -> bool {
        self.rests.iter().any(|rest| known.contains(rest))
    }
}

/// Keeps the likeliest way to take a term apart for which there is a passage with both words.
fn keep_one_split(shelves: &[Shelf<'_>], term: &mut Term, known: &HashSet<String>) -> Result<()> {
    let is_known = |part: &Variant| part.word().is_some_and(|word| known.contains(word));
    for split in std::mem::take(&mut term.splits) {
        if !split.iter().all(is_known) {
            continue;
        }
        for shelf in shelves {
            if postings::has_both(shelf.connection, &split)? {
                term.splits.push(split);
                return Ok(());
            }
        }
    }
    Ok(())
}

/// In the order of their entries.
fn candidates(
    shelves: &[Shelf<'_>],
    side: &Side,
    min: usize,
    languages: &[Language],
    joining: &[Language],
) -> Result<Vec<Candidate>> {
    let last = side.last();
    let mut found: Vec<(String, i64)> = Vec::new();
    for shelf in shelves {
        found.extend(vocabulary::words(
            shelf.connection,
            &side.entry,
            &last,
            MOST_ENTRIES,
        )?);
    }
    if shelves.len() > 1 {
        found.sort_unstable();
        found.dedup_by(|later, first| {
            let is_same = later.0 == first.0;
            if is_same {
                first.1 += later.1;
            }
            is_same
        });
    }
    let candidate = |(entry, passages): (String, i64)| Candidate {
        rests: side.rest(&entry, min, languages, joining),
        entry,
        passages,
    };
    Ok(found.into_iter().map(candidate).collect())
}
