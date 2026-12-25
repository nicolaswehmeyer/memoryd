use std::path::Path;

use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::{enable_wal, is_analysed_like_here, meta};
use crate::{Error, Options, Result, text};

/// Step `n` brings a file from version `n` to `n + 1`. Released steps never change; new ones are added at the end.
const STEPS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("metadata.sql"),
    include_str!("dates.sql"),
    include_str!("hints.sql"),
    include_str!("keys.sql"),
    include_str!("words.sql"),
    include_str!("languages.sql"),
];

/// The schema version this build writes.
pub(crate) const SCHEMA_VERSION: u32 = STEPS.len() as u32;

/// Marks the file as ours, so that another application's database is never taken for a store. Set by the first step.
const APPLICATION_ID: i64 = 0x6d65_6d64;

/// Creates or upgrades the schema. Does not touch a file that is not a store or comes from a newer version.
pub(super) fn run(connection: &mut Connection, path: &Path, options: &Options) -> Result<()> {
    // Looked at before anything is written, the switch to WAL mode included. In a transaction, because another process
    // may be creating the schema between the two things `version` reads.
    let version = version(&*connection.transaction()?, path)?;
    check_supported(version, STEPS)?;
    if !options.upgrade && version != 0 && !is_current(connection, version)? {
        return Err(Error::NeedsUpgrade {
            found: version,
            supported: SCHEMA_VERSION,
        });
    }
    enable_wal(connection, options.busy_timeout)?;
    if version < SCHEMA_VERSION {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Read again under the write lock: another process may have done the work in the meantime.
        let version = self::version(&transaction, path)?;
        upgrade(&transaction, version, STEPS)?;
        if version == 0 {
            meta::set_languages(&transaction, &options.languages)?;
            meta::set_passage_sizes(&transaction, &options.tuning.passages)?;
            meta::set(&transaction, meta::ANALYSIS, text::fingerprint())?;
        }
        transaction.commit()?;
    }
    Ok(())
}

fn is_current(connection: &Connection, version: u32) -> Result<bool> {
    Ok(version == SCHEMA_VERSION && is_analysed_like_here(connection)?)
}

/// Zero for an empty file.
fn version(connection: &Connection, path: &Path) -> Result<u32> {
    let application: i64 = connection.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    let objects: i64 =
        connection.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
    match (application, objects) {
        (0, 0) => Ok(0),
        (APPLICATION_ID, _) => meta::get(connection, meta::SCHEMA_VERSION)?
            .ok_or_else(|| Error::corrupt("the store has no schema version")),
        _ => Err(Error::NotAStore(path.to_owned())),
    }
}

fn check_supported(version: u32, steps: &[&str]) -> Result<()> {
    let supported = steps.len() as u32;
    if version > supported {
        return Err(Error::NewerSchema {
            found: version,
            supported,
        });
    }
    Ok(())
}

fn upgrade(transaction: &Transaction<'_>, version: u32, steps: &[&str]) -> Result<()> {
    check_supported(version, steps)?;
    for step in &steps[version as usize..] {
        transaction.execute_batch(step)?;
    }
    meta::set(transaction, meta::SCHEMA_VERSION, steps.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Options, Query, Store};

    #[test]
    fn the_tokenizer_keeps_identifiers_whole() {
        assert!(STEPS[0].contains(&format!("tokenchars '{}'", crate::text::JOINERS)));
    }

    #[test]
    fn metadata_survives_its_new_name() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("memory.db");
        let mut connection = Connection::open(&path).unwrap();
        let transaction = connection.transaction().unwrap();
        upgrade(&transaction, 0, &STEPS[..1]).unwrap();
        meta::set_languages(&transaction, &[]).unwrap();
        transaction
            .execute_batch(
                "INSERT INTO sources (kind, name, created, updated, meta, next_n) \
                 VALUES ('document', 'a', 0, 0, '{\"n\":1}', 0)",
            )
            .unwrap();
        transaction.commit().unwrap();
        drop(connection);
        let store = Store::open(&path, Options::default()).unwrap();
        assert_eq!(store.source("a").unwrap().metadata["n"], 1);
    }

    /// A build that knows one more step opens a file written by this one.
    #[test]
    fn an_older_file_is_upgraded_and_keeps_its_content() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("memory.db");
        let store = Store::open(&path, Options::default()).unwrap();
        store
            .put_document(&Document::new("a", "The heron nests in March."))
            .unwrap();
        drop(store);

        let step = "ALTER TABLE sources ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0";
        let next = [STEPS, &[step]].concat();
        let mut connection = Connection::open(&path).unwrap();
        let transaction = connection.transaction().unwrap();
        let version = version(&transaction, &path).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        upgrade(&transaction, version, &next).unwrap();
        transaction.commit().unwrap();
        let (found, pinned): (u32, i64) = connection
            .query_row(
                "SELECT (SELECT value FROM meta WHERE key = 'schema_version'), pinned FROM sources",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((found, pinned), (SCHEMA_VERSION + 1, 0));
        drop(connection);

        // For this build the upgraded file is one from the future.
        let error = Store::open(&path, Options::default()).err().unwrap();
        assert!(matches!(
            error,
            Error::NewerSchema { found, supported } if found == supported + 1
        ));
    }

    #[test]
    fn a_failing_step_changes_nothing() {
        let mut connection = Connection::open_in_memory().unwrap();
        let transaction = connection.transaction().unwrap();
        let steps = [
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value ANY)",
            "CREATE TABLE broken (",
        ];
        assert!(upgrade(&transaction, 0, &steps).is_err());
        drop(transaction);
        assert_eq!(version(&connection, Path::new("x")).unwrap(), 0);
    }

    #[test]
    fn reopening_changes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("memory.db");
        for _ in 0..2 {
            let store = Store::open(&path, Options::default()).unwrap();
            store
                .put_document(&Document::new("a", "The heron nests in March."))
                .unwrap();
            assert_eq!(store.search(Query::new("heron")).unwrap().len(), 1);
            assert_eq!(store.stats().unwrap().documents, 1);
        }
    }
}
