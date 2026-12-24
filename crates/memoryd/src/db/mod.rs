//! Connections, migrations and the small tables every other module relies on.

mod functions;
pub(crate) mod index;
pub(crate) mod meta;
mod migrations;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::{Error, Language, Result};

pub(crate) use migrations::SCHEMA_VERSION;

/// Prepared statements kept per connection. The crate has fewer distinct statements than this.
const STATEMENT_CACHE: usize = 128;
/// Idle read connections kept open. More readers than this work too, each opening its own connection.
const MAX_IDLE_READERS: usize = 8;

/// One writing connection and a pool of read-only ones. In WAL mode readers see the last commit and never wait for the
/// writer.
pub(crate) struct Database {
    path: PathBuf,
    busy_timeout: Duration,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
}

impl Database {
    pub(crate) fn open(
        path: &Path,
        busy_timeout: Duration,
        languages: &[Language],
    ) -> Result<Self> {
        // SQLite gives these names a private temporary database per connection.
        if path.as_os_str().is_empty() || path.as_os_str() == ":memory:" {
            return Err(Error::invalid("path", "a store needs a file"));
        }
        let mut writer = open_writer(path, busy_timeout).map_err(|error| on_open(error, path))?;
        migrations::run(&mut writer, path, busy_timeout, languages)
            .map_err(|error| on_open(error, path))?;
        Ok(Self {
            path: path.to_owned(),
            busy_timeout,
            writer: Mutex::new(writer),
            readers: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Runs `work` in one write transaction. An error or a panic rolls it back.
    pub(crate) fn write<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut writer = lock(&self.writer);
        // Taking the write lock first means a busy store is waited for here and cannot fail halfway.
        let transaction = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = work(&transaction)?;
        transaction.commit()?;
        Ok(result)
    }

    /// Runs `work` on one consistent snapshot.
    pub(crate) fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let idle = lock(&self.readers).pop();
        let mut reader = match idle {
            Some(reader) => reader,
            None => open_reader(&self.path, self.busy_timeout)?,
        };
        let result = {
            let transaction = reader.transaction()?;
            work(&transaction)
        };
        let mut readers = lock(&self.readers);
        if readers.len() < MAX_IDLE_READERS {
            readers.push(reader);
        }
        result
    }

    /// Moves the write-ahead log into the database file and empties it, so that no deleted text is left in it. Returns
    /// false when a reader on another connection was still using the log.
    pub(crate) fn purge_log(&self) -> Result<bool> {
        let writer = lock(&self.writer);
        let blocked: i64 =
            writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        Ok(blocked == 0)
    }
}

/// A panic while the lock was held cannot leave a connection in a bad state: its transaction was rolled back when it
/// was dropped.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn open_writer(path: &Path, busy_timeout: Duration) -> Result<Connection> {
    // Without SQLITE_OPEN_URI a path that starts with `file:` is just a path.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    configure(&connection, busy_timeout)?;
    // These three hold for the connection, not for the file. In WAL mode NORMAL cannot corrupt the store; a power
    // failure can undo the last commits.
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update_and_check(None, "secure_delete", true, |_| Ok(()))?;
    Ok(connection)
}

fn open_reader(path: &Path, busy_timeout: Duration) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    configure(&connection, busy_timeout)?;
    Ok(connection)
}

fn configure(connection: &Connection, busy_timeout: Duration) -> Result<()> {
    connection.busy_timeout(busy_timeout)?;
    connection.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
    functions::register(connection)?;
    Ok(())
}

/// Switches the file to WAL mode, which is recorded in the file.
fn enable_wal(connection: &Connection, busy_timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + busy_timeout;
    loop {
        let result = connection
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0));
        match result.map_err(Error::from) {
            Ok(mode) if mode == "wal" => return Ok(()),
            Ok(mode) => {
                return Err(Error::Storage(
                    format!("the file system does not support WAL mode, SQLite chose {mode:?}")
                        .into(),
                ));
            }
            // SQLite does not call the busy handler for this change of mode when two processes create the same file.
            Err(Error::Busy) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error),
        }
    }
}

fn on_open(error: Error, path: &Path) -> Error {
    let not_a_database = matches!(&error, Error::Storage(cause)
        if cause.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code)
            == Some(rusqlite::ErrorCode::NotADatabase));
    if not_a_database {
        Error::NotAStore(path.to_owned())
    } else {
        error
    }
}
