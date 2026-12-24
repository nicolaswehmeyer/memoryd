//! Passages together with their entries in the text index.
//!
//! The index is kept in step by these functions rather than by triggers. A title is part of the entry of every passage
//! of its source, so the order matters in ways a trigger on `passages` cannot see: entries must be removed while the
//! rows they were made from are still unchanged.

use rusqlite::{Connection, OptionalExtension, params};

use super::meta;
use crate::Result;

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
    connection
        .prepare_cached(
            "INSERT INTO passages_fts (rowid, title, heading, body, exact, author) \
             SELECT id, title, heading, body, exact, author FROM passage_index WHERE id = ?1",
        )?
        .execute([id])?;
    connection
        .prepare_cached("INSERT INTO passages_without_vector (passage_id) VALUES (?1)")?
        .execute([id])?;
    Ok(())
}

/// Removes a passage with its index entry and its vector. Returns whether it had a vector.
pub(crate) fn delete(connection: &Connection, id: i64) -> Result<bool> {
    connection
        .prepare_cached(
            "INSERT INTO passages_fts (passages_fts, rowid, title, heading, body, exact, author) \
             SELECT 'delete', id, title, heading, body, exact, author FROM passage_index WHERE id = ?1",
        )?
        .execute([id])?;
    let vectors = connection
        .prepare_cached("DELETE FROM vectors WHERE passage_id = ?1")?
        .execute([id])?;
    if vectors > 0 {
        meta::add(connection, meta::VECTOR_REMOVALS, 1)?;
    }
    connection
        .prepare_cached("DELETE FROM passages_without_vector WHERE passage_id = ?1")?
        .execute([id])?;
    connection
        .prepare_cached("DELETE FROM passages WHERE id = ?1")?
        .execute([id])?;
    Ok(vectors > 0)
}

/// Changes the title of a source and the index entries of all its passages.
pub(crate) fn set_title(
    connection: &Connection,
    source_id: i64,
    title: Option<&str>,
) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO passages_fts (passages_fts, rowid, title, heading, body, exact, author) \
             SELECT 'delete', id, title, heading, body, exact, author FROM passage_index \
             WHERE id IN (SELECT id FROM passages WHERE source_id = ?1)",
        )?
        .execute([source_id])?;
    connection
        .prepare_cached("UPDATE sources SET title = ?2 WHERE id = ?1")?
        .execute(params![source_id, title])?;
    connection
        .prepare_cached(
            "INSERT INTO passages_fts (rowid, title, heading, body, exact, author) \
             SELECT id, title, heading, body, exact, author FROM passage_index \
             WHERE id IN (SELECT id FROM passages WHERE source_id = ?1)",
        )?
        .execute([source_id])?;
    Ok(())
}

/// Size of the text index.
pub(crate) struct Totals {
    pub(crate) passages: u64,
    pub(crate) tokens: u64,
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
        tokens: numbers.sum(),
    })
}

/// Number of tokens of a passage from its row in the FTS5 table `passages_fts_docsize`, one number per column.
pub(crate) fn token_count(sizes: &[u8]) -> u64 {
    varints(sizes).sum()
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

pub(crate) fn rebuild(connection: &Connection) -> Result<()> {
    connection.execute(
        "INSERT INTO passages_fts (passages_fts) VALUES ('rebuild')",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use crate::{Conversation, Document, Language, Options, Query, Store, Turn};

    /// Compares every index entry with what the passages would give now.
    fn check(store: &Store) {
        store
            .database
            .write(|transaction| {
                transaction.execute(
                    "INSERT INTO passages_fts (passages_fts, rank) VALUES ('integrity-check', 1)",
                    [],
                )?;
                let totals = super::totals(transaction)?;
                let mut statement = transaction.prepare("SELECT sz FROM passages_fts_docsize")?;
                let sizes: Vec<Vec<u8>> = statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                assert_eq!(totals.passages, sizes.len() as u64);
                assert_eq!(
                    totals.tokens,
                    sizes
                        .iter()
                        .map(|sizes| super::token_count(sizes))
                        .sum::<u64>()
                );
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
        assert_eq!(store.search(&Query::new("heron")).unwrap().len(), 1);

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
                if n % 2 == 0 {
                    store.set_languages(&[Language::German, Language::French]).unwrap();
                } else {
                    store.set_languages(&[]).unwrap();
                }
                check(&store);
            }
            store.delete_source("t").unwrap();
            check(&store);
            store.delete_source("d").unwrap();
            check(&store);
        }
    }
}
