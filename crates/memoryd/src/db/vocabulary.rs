//! The vocabulary of the text index as a table: a row for every word of every passage.

use rusqlite::Connection;

/// Name of the table, which exists for a connection and not in the file.
pub(crate) const VOCABULARY: &str = "passages_vocabulary";

pub(super) fn attach(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(&format!(
        "CREATE VIRTUAL TABLE temp.{VOCABULARY} USING fts5vocab (main, passages_fts, instance)"
    ))
}
