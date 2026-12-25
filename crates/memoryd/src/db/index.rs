//! Passages together with their entries in the text index.
//!
//! The index is kept in step by these functions rather than by triggers. A title is part of the entry of every passage
//! of its source, so the order matters in ways a trigger on `passages` cannot see: entries must be removed while the
//! rows they were made from are still unchanged.

use std::ops::RangeInclusive;

use rusqlite::{Connection, OptionalExtension, Params, Row, params};

use super::{languages, meta, words};
use crate::Result;
use crate::text::{Tongue, Written};

/// The columns of the index as the passages give them, and how each passage is written.
const ENTRIES: &str =
    "SELECT id, title, heading, body, exact, author, hints, ends, languages FROM passage_index";
const COLUMNS: usize = 7;

#[derive(Clone, Copy)]
enum Change {
    /// For passages that nothing is known about yet.
    Insert,
    Add,
    /// The rows the entries were made from have to be unchanged.
    Remove,
}

/// Writes or removes the entries of the passages that `which` selects.
fn change_entries(
    connection: &Connection,
    change: Change,
    which: &str,
    parameters: impl Params + Clone,
) -> Result<()> {
    let choice = languages::choice(connection)?;
    if !matches!(change, Change::Remove) {
        let are_new = matches!(change, Change::Insert);
        languages::tell(connection, choice, are_new, which, parameters.clone())?;
    }
    let mut entries = connection.prepare_cached(&format!("{ENTRIES} {which}"))?;
    let mut write = connection.prepare_cached(match change {
        Change::Insert | Change::Add => {
            "INSERT INTO passages_fts (rowid, title, heading, body, exact, author, hints, ends) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
        }
        Change::Remove => {
            "INSERT INTO passages_fts (passages_fts, rowid, title, heading, body, exact, author, hints, ends) \
             VALUES ('delete', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
        }
    })?;
    let mut rows = entries.query(parameters)?;
    while let Some(row) = rows.next()? {
        let mut columns = [""; COLUMNS];
        for (index, column) in columns.iter_mut().enumerate() {
            *column = text_of(row, index + 1)?;
        }
        let [title, heading, body, exact, author, hints, ends] = columns;
        let id: i64 = row.get(0)?;
        write.execute(params![
            id, title, heading, body, exact, author, hints, ends
        ])?;
        let written: Option<i64> = row.get(COLUMNS + 1)?;
        let written = written.and_then(Written::from_code);
        let written = written.unwrap_or_else(|| choice.base());
        if written.all.iter().any(Tongue::joins_words) {
            let entry = words::Entry::new(&[title, heading, body, exact, author, hints], ends);
            match change {
                Change::Insert | Change::Add => entry.add(connection)?,
                Change::Remove => entry.note_removed(connection)?,
            }
        }
    }
    Ok(())
}

fn text_of<'a>(row: &'a Row<'_>, column: usize) -> Result<&'a str> {
    let text = row.get_ref(column)?.as_str();
    Ok(text.map_err(rusqlite::Error::from)?)
}

/// The items `?2` to `?3` of the source `?1`.
const ITEMS: &str =
    "WHERE id IN (SELECT id FROM passages WHERE source_id = ?1 AND n BETWEEN ?2 AND ?3)";
/// A single passage.
const PASSAGE: &str = "WHERE id = ?1";

pub(crate) struct NewPassage<'a> {
    pub(crate) source_id: i64,
    pub(crate) position: i64,
    pub(crate) n: u32,
    pub(crate) part: u32,
    pub(crate) heading: &'a str,
    pub(crate) text: &'a str,
}

pub(crate) fn insert(connection: &Connection, passage: &NewPassage<'_>) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO passages (source_id, position, n, part, heading, text) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute(params![
            passage.source_id,
            passage.position,
            passage.n,
            passage.part,
            passage.heading,
            passage.text
        ])?;
    let id = connection.last_insert_rowid();
    change_entries(connection, Change::Insert, PASSAGE, [id])?;
    connection
        .prepare_cached("INSERT INTO passages_without_vector (passage_id) VALUES (?1)")?
        .execute([id])?;
    Ok(())
}

/// What went with a passage.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Removed {
    pub(crate) vectors: usize,
    pub(crate) hints: usize,
}

impl std::ops::AddAssign for Removed {
    fn add_assign(&mut self, other: Self) {
        self.vectors += other.vectors;
        self.hints += other.hints;
    }
}

/// Removes a passage with its index entry, its hints and its vector.
pub(crate) fn delete(connection: &Connection, id: i64) -> Result<Removed> {
    change_entries(connection, Change::Remove, PASSAGE, [id])?;
    // The entry of the first piece was the only one with them.
    let hints = connection
        .prepare_cached(
            "DELETE FROM hints WHERE (source_id, n) IN \
             (SELECT source_id, n FROM passages WHERE id = ?1 AND part = 0)",
        )?
        .execute([id])?;
    let vectors = connection
        .prepare_cached("DELETE FROM vectors WHERE passage_id = ?1")?
        .execute([id])?;
    if vectors > 0 {
        meta::add(connection, meta::VECTOR_REMOVALS, 1)?;
    }
    languages::forget(connection, id)?;
    connection
        .prepare_cached("DELETE FROM passages_without_vector WHERE passage_id = ?1")?
        .execute([id])?;
    connection
        .prepare_cached("DELETE FROM passages WHERE id = ?1")?
        .execute([id])?;
    Ok(Removed { vectors, hints })
}

/// Runs `change` between removing and writing the index entries of the items with these numbers, for a change to
/// something that is part of the entries.
pub(crate) fn replace_entries(
    connection: &Connection,
    source_id: i64,
    items: RangeInclusive<u32>,
    change: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let items = params![source_id, items.start(), items.end()];
    change_entries(connection, Change::Remove, ITEMS, items)?;
    change()?;
    change_entries(connection, Change::Add, ITEMS, items)
}

/// Changes the title of a source and the index entries of all its passages.
pub(crate) fn set_title(
    connection: &Connection,
    source_id: i64,
    title: Option<&str>,
) -> Result<()> {
    replace_entries(connection, source_id, 0..=u32::MAX, || {
        connection
            .prepare_cached("UPDATE sources SET title = ?2 WHERE id = ?1")?
            .execute(params![source_id, title])?;
        Ok(())
    })
}

/// Size of the text index.
pub(crate) struct Totals {
    pub(crate) passages: u64,
    pub(crate) tokens: Tokens,
}

/// Numbers of tokens in the text index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub(crate) all: u64,
    /// Without the hints and the second entries of long words, which are no part of the length of a text.
    pub(crate) text: u64,
}

/// Title, heading, body, identifiers and author.
const TEXT_COLUMNS: usize = 5;

impl Tokens {
    /// From one number for each column.
    fn read(mut columns: impl Iterator<Item = u64>) -> Self {
        let text = columns.by_ref().take(TEXT_COLUMNS).sum();
        Self {
            text,
            all: text + columns.sum::<u64>(),
        }
    }

    /// Of a passage, from its row in the FTS5 table `passages_fts_docsize`.
    pub(crate) fn of_passage(sizes: &[u8]) -> Self {
        Self::read(varints(sizes))
    }
}

/// Reads the totals FTS5 itself keeps for BM25: its "averages record", the number of rows followed by the number of
/// tokens in each column. Counting the passages instead would read a whole index for every search.
pub(crate) fn totals(connection: &Connection) -> Result<Totals> {
    let record: Option<Vec<u8>> = connection
        .prepare_cached("SELECT block FROM passages_fts_data WHERE id = 1")?
        .query_row([], |row| row.get(0))
        .optional()?;
    let record = record.unwrap_or_default();
    let mut numbers = varints(&record);
    Ok(Totals {
        passages: numbers.next().unwrap_or(0),
        tokens: Tokens::read(numbers),
    })
}

/// Numbers in the variable-length format of SQLite: big-endian groups of seven bits, all but the last marked with the
/// high bit, and a ninth byte that counts in full.
fn varints(mut bytes: &[u8]) -> impl Iterator<Item = u64> {
    std::iter::from_fn(move || {
        let mut value = 0;
        for index in 0..9 {
            let (&byte, rest) = bytes.split_first()?;
            bytes = rest;
            if index == 8 {
                return Some(value << 8 | u64::from(byte));
            }
            value = value << 7 | u64::from(byte & 0x7f);
            if byte < 0x80 {
                break;
            }
        }
        Some(value)
    })
}

/// Writes the entry of every passage anew.
pub(crate) fn rebuild(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "INSERT INTO passages_fts (passages_fts) VALUES ('delete-all'); DELETE FROM words;",
    )?;
    languages::clear(connection)?;
    change_entries(connection, Change::Insert, "", [])
}

/// What is left to do before a transaction that changed the index is committed.
pub(super) fn finish(connection: &Connection) -> Result<()> {
    words::settle(connection)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use crate::{Conversation, Document, Hint, Language, Options, Origin, Query, Store, Turn};

    fn all(connection: &rusqlite::Connection, query: &str) -> crate::Result<Vec<String>> {
        let mut statement = connection.prepare(query)?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every word of a passage is found, and there is none in the table that no passage has.
    fn check_words(connection: &rusqlite::Connection) -> crate::Result<()> {
        let columns =
            "SELECT title || ' ' || heading || ' ' || body || ' ' || hints FROM passage_index";
        let texts = all(connection, columns)?.join(" ");
        let entry = super::words::Entry::new(&[&texts], "");
        let mut found = super::words::in_table(connection, entry.words())?;
        found.extend(super::words::left_out(connection, entry.words())?);
        for word in entry.words() {
            assert!(found.contains(word), "{word}");
        }
        for word in all(connection, "SELECT word FROM words")? {
            assert!(super::words::is_in_index(connection, &word)?, "{word}");
        }
        Ok(())
    }

    /// Compares every index entry with what the passages would give now.
    fn check(store: &Store) {
        store
            .database
            .write(|transaction| {
                transaction.execute(
                    "INSERT INTO passages_fts (passages_fts, rank) VALUES ('integrity-check', 1)",
                    [],
                )?;
                if super::super::typeahead::is_on(transaction)? {
                    transaction.execute(
                        "INSERT INTO typeahead_fts (typeahead_fts, rank) VALUES ('integrity-check', 1)",
                        [],
                    )?;
                }
                check_words(transaction)?;
                let totals = super::totals(transaction)?;
                let mut statement = transaction.prepare("SELECT sz FROM passages_fts_docsize")?;
                let sizes: Vec<Vec<u8>> = statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                assert_eq!(totals.passages, sizes.len() as u64);
                let tokens = |of: fn(super::Tokens) -> u64| -> u64 {
                    let sizes = sizes.iter();
                    sizes
                        .map(|sizes| of(super::Tokens::of_passage(sizes)))
                        .sum()
                };
                assert_eq!(totals.tokens.all, tokens(|tokens| tokens.all));
                assert_eq!(totals.tokens.text, tokens(|tokens| tokens.text));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn varints_are_read_like_sqlite_writes_them() {
        let bytes = [
            0x05, 0x81, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x81,
        ];
        let numbers: Vec<_> = super::varints(&bytes).collect();
        assert_eq!(numbers, [5, 128, u64::MAX]);
    }

    /// Two builds with different Unicode tables or stemmers can use one file. The second one must not remove entries
    /// by repeating what the first one never wrote.
    #[test]
    fn an_index_of_another_analysis_is_built_again() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("memory.db");
        let document = Document::new("d", "The heron nests in March.");
        let as_if_from_another_build = |store: &Store| {
            store
                .database
                .write(|transaction| {
                    transaction.execute_batch(
                        "INSERT INTO passages_fts (passages_fts) VALUES ('delete-all'); \
                         INSERT INTO passages_fts (rowid, body) SELECT id, 'other words' FROM passages;",
                    )?;
                    super::meta::set(transaction, super::meta::ANALYSIS, "another")
                })
                .unwrap();
        };
        let store = Store::open(&path, Options::default()).unwrap();
        store.put_document(&document).unwrap();

        as_if_from_another_build(&store);
        drop(store);
        let store = Store::open(&path, Options::default()).unwrap();
        check(&store);
        assert_eq!(store.search(Query::new("heron")).unwrap().len(), 1);

        // Also when the other build comes later, while this one has the store open.
        as_if_from_another_build(&store);
        store.delete_source("d").unwrap();
        check(&store);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn the_index_follows_every_write(
            versions in prop::collection::vec(("\\PC{0,8}", "(\\PC{0,60}|# \\w{1,8}|\\n|[a-z ]{0,400}\\. ){0,12}"), 1..6),
        ) {
            let directory = tempfile::tempdir().unwrap();
            let store = Store::open(directory.path().join("memory.db"), Options::default()).unwrap();
            store.set_typeahead(versions.len() % 2 == 0).unwrap();
            for (n, (title, text)) in versions.iter().enumerate() {
                let document = Document {
                    title: Some(title.clone()),
                    ..Document::new("d", text.clone())
                };
                store.put_document(&document).unwrap();
                check(&store);
                let conversation = Conversation {
                    title: Some(title.clone()),
                    ..Conversation::from("t")
                };
                store.put_turns(conversation, &[Turn::new("user", text.clone())]).unwrap();
                check(&store);
                // Hints for a source and a piece of it, and a turn that changes under its key.
                store
                    .put_hints(&[
                        Hint::new(Origin::Source("d".to_owned()), title.clone()),
                        Hint::new(Origin::Item(store.turns("t").unwrap()[0].reference.clone()), text.clone()),
                    ])
                    .unwrap();
                check(&store);
                store.replace_turns("k", &[Turn::new(format!("role{n}"), text.clone()).key("a")]).unwrap();
                check(&store);
                if n % 2 == 0 {
                    store.set_languages(&[Language::German, Language::French]).unwrap();
                } else {
                    store.set_languages(&[Language::Automatic]).unwrap();
                }
                check(&store);
            }
            for source in ["k", "t"] {
                store.delete_source(source).unwrap();
                check(&store);
            }
            store.delete_source("d").unwrap();
            check(&store);
        }
    }
}
