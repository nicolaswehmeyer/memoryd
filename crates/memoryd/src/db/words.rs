//! The table `words`, in which many words are looked up at a time to learn whether a passage has them. One lookup in the
//! text index takes a hundred times as long.
//!
//! It does not have every word. In a language with compounds nearly every long word is one, and new: writing them all at
//! random places of a table would take longer than everything else. So a long word that ends with another word of the table
//! is [left out](Entry::is_left_out), and only such a one has to be looked up in the index.
//!
//! A word is there as long as a passage has it. Those of new entries are added at once. Those of removed ones are noted, and
//! at the end of the transaction the ones go that no passage has any more.

use std::collections::HashSet;

use rusqlite::Connection;

use super::vocabulary;
use crate::text::{Side, Tongue, is_long};
use crate::{Language, Result};

/// Notes the words of removed entries. Belongs to the writing connection and to its transaction.
const REMOVED: &str = "removed_words";
/// Fewer letters are no word that a long one is taken to end with.
const SHORTEST_END: usize = 4;

/// For the writing connection.
pub(super) fn attach(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(&format!(
        "CREATE TEMP TABLE {REMOVED} (word TEXT PRIMARY KEY) WITHOUT ROWID"
    ))
}

/// A word of the index in a language that writes compounds as one word, and the same without its tag.
#[derive(Clone, Copy)]
struct Joining<'a> {
    tagged: &'a str,
    word: &'a str,
    language: Language,
}

impl<'a> Joining<'a> {
    /// `None` for a word that can be no part of a compound: one of another language, one with something else than Latin
    /// letters, or one with fewer than a stem has at least.
    fn read(tagged: &'a str) -> Option<Self> {
        const SHORTEST_STEM: usize = 3;
        let is_latin = |c: char| c <= '\u{24f}' && c.is_alphabetic();
        let languages = Language::ALL.into_iter();
        let (language, word) = languages
            .filter(|language| language.joins_words())
            .find_map(|language| {
                let word = tagged.strip_prefix(Tongue::In(language).tag())?;
                Some((language, word))
            })?;
        (word.len() >= SHORTEST_STEM && word.chars().all(is_latin)).then_some(Self {
            tagged,
            word,
            language,
        })
    }

    /// Every end of a long word that can be a word, and leaves enough of it, with its tag.
    fn ends(self) -> impl Iterator<Item = String> {
        let letters = self.word.chars().count();
        let starts = self.word.char_indices().map(|(place, _)| place);
        starts
            .enumerate()
            .filter(move |(before, _)| *before >= SHORTEST_END && letters - before >= SHORTEST_END)
            .map(move |(_, place)| {
                format!("{}{}", Tongue::In(self.language).tag(), &self.word[place..])
            })
    }

    fn ends_with_known(self, known: &HashSet<String>) -> bool {
        self.ends().any(|end| known.contains(&end))
    }
}

/// Long words that can be a compound, by the words they may end with.
fn long<'a>(words: impl IntoIterator<Item = &'a str>) -> Vec<Joining<'a>> {
    let words = words.into_iter().filter_map(Joining::read);
    words.filter(|joining| is_long(joining.word)).collect()
}

fn known_ends(connection: &Connection, long: &[Joining<'_>]) -> Result<HashSet<String>> {
    let ends: Vec<String> = long.iter().copied().flat_map(Joining::ends).collect();
    in_table(connection, ends.iter().map(String::as_str))
}

/// The words of an entry of the index that can be a part of a compound.
pub(super) struct Entry<'a> {
    words: HashSet<&'a str>,
    /// Its column for compounds.
    ends: HashSet<&'a str>,
}

impl<'a> Entry<'a> {
    pub(super) fn new(columns: &[&'a str], ends: &'a str) -> Self {
        let words = columns.iter().flat_map(|column| column.split(' '));
        Self {
            words: words.filter(|word| Joining::read(word).is_some()).collect(),
            ends: ends.split(' ').collect(),
        }
    }

    #[cfg(test)]
    pub(super) fn words(&self) -> impl Iterator<Item = &str> {
        self.words.iter().copied()
    }

    /// Whether a long word, which ends with one of `known`, is not in the table. It has to be found again by that end, if the
    /// shorter word goes, and so needs its entry for compounds.
    fn is_left_out(&self, long: Joining<'_>, known: &HashSet<String>) -> bool {
        let entry = Side::end(long.word, long.language).entry;
        long.ends_with_known(known) && self.ends.contains(entry.as_str())
    }

    pub(super) fn add(&self, connection: &Connection) -> Result<()> {
        let long = long(self.words.iter().copied());
        let others: HashSet<&str> = long.iter().map(|long| long.tagged).collect();
        insert(connection, self.words.difference(&others).copied())?;
        if long.is_empty() {
            return Ok(());
        }
        let known = known_ends(connection, &long)?;
        let new = long
            .into_iter()
            .filter(|word| !self.is_left_out(*word, &known));
        insert(connection, new.map(|word| word.tagged))
    }

    /// Notes that the entry is gone.
    pub(super) fn note_removed(&self, connection: &Connection) -> Result<()> {
        connection
            .prepare_cached(&format!(
                "INSERT OR IGNORE INTO temp.{REMOVED} SELECT value FROM json_each(?1)"
            ))?
            .execute([json(self.words.iter().copied())])?;
        Ok(())
    }
}

fn insert<'a>(connection: &Connection, words: impl IntoIterator<Item = &'a str>) -> Result<()> {
    connection
        .prepare_cached("INSERT OR IGNORE INTO words SELECT value FROM json_each(?1)")?
        .execute([json(words)])?;
    Ok(())
}

/// Forgets the words that went with the last passage that had them.
pub(super) fn settle(connection: &Connection) -> Result<()> {
    let mut statement = connection.prepare_cached(&format!("SELECT word FROM temp.{REMOVED}"))?;
    let words: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if words.is_empty() {
        return Ok(());
    }
    let mut forget = connection.prepare_cached("DELETE FROM words WHERE word = ?1")?;
    let mut gone = Vec::new();
    for word in words {
        if !is_in_index(connection, &word)? && forget.execute([&word])? > 0 {
            gone.push(word);
        }
    }
    if !gone.is_empty() {
        vocabulary::attach_words(connection)?;
        for word in &gone {
            add_those_ending_with(connection, word)?;
        }
        vocabulary::detach_words(connection)?;
    }
    connection
        .prepare_cached(&format!("DELETE FROM temp.{REMOVED}"))?
        .execute([])?;
    Ok(())
}

/// A word that is gone was the reason to leave out those that end with it.
fn add_those_ending_with(connection: &Connection, word: &str) -> Result<()> {
    let Some(Joining { word, language, .. }) = Joining::read(word) else {
        return Ok(());
    };
    let side = Side::end(word, language);
    for (entry, _) in vocabulary::words(connection, &side.entry, &side.last(), u32::MAX)? {
        let longer = format!("{}{}", Tongue::In(language).tag(), side.word_of(&entry));
        if Joining::read(&longer).is_some() && is_in_index(connection, &longer)? {
            insert(connection, [longer.as_str()])?;
        }
    }
    Ok(())
}

/// Those of some words of the index that are in the table.
pub(crate) fn in_table<'a>(
    connection: &Connection,
    words: impl IntoIterator<Item = &'a str>,
) -> Result<HashSet<String>> {
    Ok(connection
        .prepare_cached(
            "SELECT known.word FROM json_each(?1) asked CROSS JOIN words known ON known.word = asked.value",
        )?
        .query_map([json(words)], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Those of some words of the index that are not in the table and still in the index.
pub(crate) fn left_out<'a>(
    connection: &Connection,
    words: impl IntoIterator<Item = &'a str>,
) -> Result<HashSet<String>> {
    let long = long(words);
    if long.is_empty() {
        return Ok(HashSet::new());
    }
    let known = known_ends(connection, &long)?;
    let mut found = HashSet::new();
    for word in long {
        if word.ends_with_known(&known) && is_in_index(connection, word.tagged)? {
            found.insert(word.tagged.to_owned());
        }
    }
    Ok(found)
}

pub(super) fn is_in_index(connection: &Connection, word: &str) -> Result<bool> {
    Ok(connection
        .prepare_cached("SELECT 1 FROM passages_fts WHERE passages_fts MATCH ?1 LIMIT 1")?
        .exists([format!("\"{word}\"")])?)
}

/// Words without anything that JSON has to escape.
fn json<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let mut list = String::from("[");
    for word in words {
        if list.len() > 1 {
            list.push(',');
        }
        list.push('"');
        list.push_str(word);
        list.push('"');
    }
    list.push(']');
    list
}
