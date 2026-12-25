//! The index for search while somebody types. A store has none until it is asked for, and triggers keep it in step.

use rusqlite::Connection;

use crate::Result;

const TRIGGERS: [&str; 8] = [
    "typeahead_passage_added",
    "typeahead_passage_removed",
    "typeahead_source_added",
    "typeahead_source_removed",
    "typeahead_title_leaves",
    "typeahead_title_comes",
    "typeahead_author_leaves",
    "typeahead_author_comes",
];

pub(crate) fn is_on(connection: &Connection) -> Result<bool> {
    Ok(connection
        .prepare_cached(
            "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'typeahead_fts'",
        )?
        .exists([])?)
}

pub(crate) fn set(connection: &Connection, on: bool) -> Result<()> {
    if on == is_on(connection)? {
        return Ok(());
    }
    if on {
        connection.execute_batch(include_str!("typeahead.sql"))?;
        return Ok(());
    }
    for trigger in TRIGGERS {
        connection.execute_batch(&format!("DROP TRIGGER {trigger}"))?;
    }
    connection.execute_batch(
        "DROP TABLE typeahead_fts; DROP VIEW typeahead_index; DROP VIEW typeahead_passages",
    )?;
    Ok(())
}

/// Builds the index again if there is one, with the triggers of this version.
pub(super) fn rebuild(connection: &Connection) -> Result<()> {
    if is_on(connection)? {
        set(connection, false)?;
        set(connection, true)?;
    }
    Ok(())
}
