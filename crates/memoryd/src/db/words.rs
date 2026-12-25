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
use crate::text::{Side, is_long, joining};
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

/// Whether the store has the table for something.
pub(super) fn are_kept(languages: &[Language]) -> bool {
    !joining(languages).is_empty()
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
            words: words.filter(|word| can_be_part(word)).collect(),
            ends: ends.split(' ').collect(),
        }
    }

    #[cfg(test)]
    pub(super) fn words(&self) -> impl Iterator<Item = &str> {
        self.words.iter().copied()
    }

    /// Whether a long word, which ends with one of `known`, is not in the table. It has to be found again by that end, if the
    /// shorter word goes, and so needs its entry for compounds.
    fn is_left_out(&self, word: &str, known: &HashSet<String>) -> bool {
        ends_with_known(word, known) && self.ends.contains(Side::end(word).entry.as_str())
    }

    pub(super) fn add(&self, connection: &Connection) -> Result<()> {
        let (long, short): (Vec<&str>, Vec<&str>) =
            self.words.iter().copied().partition(|word| is_long(word));
        insert(connection, short)?;
        if long.is_empty() {
            return Ok(());
        }
        let known = in_table(connection, long.iter().flat_map(|word| ends_of(word)))?;
        let new = long
            .into_iter()
            .filter(|word| !self.is_left_out(word, &known));
        insert(connection, new)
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

/// Whether a word has only Latin letters, as those of all languages with compounds, and as many as a stem has at least.
fn can_be_part(word: &str) -> bool {
    const SHORTEST_STEM: usize = 3;
    let is_latin = |c: char| c <= '\u{24f}' && c.is_alphabetic();
    word.len() >= SHORTEST_STEM && word.chars().all(is_latin)
}

/// Every end of a long word that can be a word, and leaves enough of it.
fn ends_of(word: &str) -> impl Iterator<Item = &str> {
    let letters = word.chars().count();
    let starts = word.char_indices().map(|(at, _)| at);
    starts
        .enumerate()
        .filter(move |(before, _)| *before >= SHORTEST_END && letters - before >= SHORTEST_END)
        .map(|(_, at)| &word[at..])
}

fn ends_with_known(word: &str, known: &HashSet<String>) -> bool {
    ends_of(word).any(|end| known.contains(end))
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
    let side = Side::end(word);
    for (entry, _) in vocabulary::words(connection, &side.entry, &side.last(), u32::MAX)? {
        let longer = Side::word_of(&entry);
        if can_be_part(&longer) && is_in_index(connection, &longer)? {
            insert(connection, [longer.as_str()])?;
        }
    }
    Ok(())
}

/// Those of some words of letters that are in the table.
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

/// Those of some words of letters that are not in the table and still in the index.
pub(crate) fn left_out<'a>(
    connection: &Connection,
    words: impl IntoIterator<Item = &'a str>,
) -> Result<HashSet<String>> {
    let long: Vec<&str> = words.into_iter().filter(|word| is_long(word)).collect();
    if long.is_empty() {
        return Ok(HashSet::new());
    }
    let known = in_table(connection, long.iter().flat_map(|word| ends_of(word)))?;
    let mut found = HashSet::new();
    for word in long {
        if ends_with_known(word, &known) && is_in_index(connection, word)? {
            found.insert(word.to_owned());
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
