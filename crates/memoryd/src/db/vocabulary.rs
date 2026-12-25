//! The vocabulary of the text index as tables, which exist for a connection and not in the file.

use rusqlite::Connection;

/// A row for every word of every passage.
pub(crate) const VOCABULARY: &str = "passages_vocabulary";
/// A row for every word, with the number of its passages.
const WORDS: &str = "passages_words";

pub(super) fn attach(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(&format!(
        "CREATE VIRTUAL TABLE temp.{VOCABULARY} USING fts5vocab (main, passages_fts, instance)"
    ))?;
    attach_words(connection)
}

/// Only what [`words`] needs. The writing connection has it no longer than that.
pub(super) fn attach_words(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(&format!(
        "CREATE VIRTUAL TABLE temp.{WORDS} USING fts5vocab (main, passages_fts, row)"
    ))
}

pub(super) fn detach_words(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(&format!("DROP TABLE temp.{WORDS}"))
}

/// The first words of the index from one to another, both included, each with the number of its passages.
pub(crate) fn words(
    connection: &Connection,
    from: &str,
    to: &str,
    limit: u32,
) -> rusqlite::Result<Vec<(String, i64)>> {
    connection
        .prepare_cached(&format!(
            "SELECT term, doc FROM temp.{WORDS} WHERE term >= ?1 AND term <= ?2 LIMIT ?3"
        ))?
        .query_map((from, to, limit), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}
