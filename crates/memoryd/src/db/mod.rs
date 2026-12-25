//! Connections, migrations and the small tables every other module relies on.

pub(crate) mod file;
mod functions;
pub(crate) mod index;
pub(crate) mod languages;
pub(crate) mod meta;
mod migrations;
pub(crate) mod typeahead;
pub(crate) mod vocabulary;
pub(crate) mod words;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::background::Writes;
use crate::error::StorageErrorKind;
use crate::{Error, Options, Result, text};

pub(crate) use migrations::SCHEMA_VERSION;

/// Prepared statements kept per connection. The crate has fewer distinct statements than this.
const STATEMENT_CACHE: usize = 128;
/// Pages of the file that a connection keeps, once it has read them. SQLite keeps 2 MiB by default, less than one search in
/// a store of 100,000 passages reads.
const PAGE_CACHE_KIB: i64 = 8 * 1024;
/// Idle read connections kept open. More readers than this work too, each opening its own connection.
const MAX_IDLE_READERS: usize = 8;
/// Pause between two attempts to empty the log.
const PURGE_INTERVAL: Duration = Duration::from_millis(2);
/// The log is cut back to this size after it was moved into the database, instead of keeping the size of the largest
/// import.
const MAX_IDLE_LOG_BYTES: i64 = 16 * 1024 * 1024;

/// One writing connection and a pool of read-only ones. In WAL mode readers see the last commit and never wait for the
/// writer.
pub(crate) struct Database {
    path: PathBuf,
    busy_timeout: Duration,
    /// Before the writer, because fields are dropped in order: the last connection to close moves the log into the
    /// database file, and one that can only read cannot do that.
    readers: Mutex<Vec<Connection>>,
    /// `None` once the database is closed.
    writer: Mutex<Option<Connection>>,
    pub(crate) writes: Writes,
}

impl Database {
    pub(crate) fn open(path: &Path, options: &Options) -> Result<Self> {
        // SQLite gives these names a private temporary database per connection.
        if path.as_os_str().is_empty() || path.as_os_str() == ":memory:" {
            return Err(Error::invalid("path", "a store needs a file"));
        }
        file::ensure(path);
        let mut writer =
            open_writer(path, options.busy_timeout).map_err(|error| on_open(error, path))?;
        migrations::run(&mut writer, path, options).map_err(|error| on_open(error, path))?;
        let database = Self {
            path: path.to_owned(),
            busy_timeout: options.busy_timeout,
            readers: Mutex::new(Vec::new()),
            writer: Mutex::new(Some(writer)),
            writes: Writes::default(),
        };
        if database.read(|connection| Ok(!is_analysed_like_here(connection)?))? {
            database.write(|_| Ok(()))?;
        }
        Ok(database)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Runs `work` in one write transaction. An error or a panic rolls it back.
    pub(crate) fn write<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let result = {
            let mut writer = lock(&self.writer);
            let writer = writer.as_mut().ok_or(Error::Closed)?;
            write_with(writer, work).map_err(|error| error.in_file(&self.path))?
        };
        self.writes.add();
        Ok(result)
    }

    /// Runs `work` on one consistent snapshot.
    pub(crate) fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let snapshot = self.snapshot()?;
        work(&snapshot).map_err(|error| error.in_file(&self.path))
    }

    /// The content at the time of the first read, for as long as the snapshot lives.
    pub(crate) fn snapshot(&self) -> Result<Snapshot<'_>> {
        let reader = self.reader()?;
        let begun = reader.execute_batch("BEGIN").map_err(Error::from);
        begun.map_err(|error| error.in_file(&self.path))?;
        Ok(Snapshot {
            database: self,
            reader: Some(reader),
        })
    }

    fn reader(&self) -> Result<Connection> {
        let idle = lock(&self.readers).pop();
        let open = || open_reader(&self.path, self.busy_timeout);
        idle.map_or_else(open, Ok)
            .map_err(|error| error.in_file(&self.path))
    }

    fn put_back(&self, reader: Connection) {
        let mut readers = lock(&self.readers);
        if readers.len() < MAX_IDLE_READERS {
            readers.push(reader);
        }
    }

    /// Moves the write-ahead log into the database file and empties it, so that no deleted text is left in it. Returns
    /// false when a reader or another process was still using the log at the end of `patience`.
    ///
    /// The time is spent without the lock on the writer, so nobody but the caller waits for the reader.
    pub(crate) fn purge_log(&self, patience: Duration) -> Result<bool> {
        let deadline = Instant::now() + patience;
        loop {
            let purged = match &*lock(&self.writer) {
                Some(writer) => self.try_purge(writer),
                None => Err(Error::Closed),
            };
            let purged = purged.map_err(|error| error.in_file(&self.path))?;
            if purged || Instant::now() >= deadline {
                return Ok(purged);
            }
            thread::sleep(PURGE_INTERVAL);
        }
    }

    fn try_purge(&self, writer: &Connection) -> Result<bool> {
        // SQLite would wait for readers up to the busy timeout.
        writer.busy_timeout(Duration::ZERO)?;
        let blocked = writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            row.get::<_, i64>(0)
        });
        writer.busy_timeout(self.busy_timeout)?;
        match blocked.map_err(Error::from) {
            Ok(blocked) => Ok(blocked == 0),
            Err(Error::Busy) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn purge_patiently(&self) -> Result<bool> {
        self.purge_log(self.busy_timeout)
    }

    /// Writes a copy of the last commit into the empty file at `target`.
    pub(crate) fn copy_to(&self, target: &Path) -> Result<()> {
        let Some(name) = target.to_str() else {
            return Err(Error::invalid("path", "must be valid Unicode"));
        };
        // `VACUUM INTO` reads one snapshot, so writers neither wait for it nor make it start over, as they would with
        // the online backup API. It must not run inside a transaction.
        let reader = self.reader()?;
        let copied = reader.execute("VACUUM INTO ?1", [name]);
        self.put_back(reader);
        copied.map_err(|error| Error::from(error).in_file(&self.path))?;
        Ok(())
    }

    /// Closes every connection; nothing may be running. When this was the last user of the file, everything is in the database
    /// file afterwards and its companions are gone.
    pub(crate) fn close(&self) -> Result<()> {
        lock(&self.readers).clear();
        let Some(writer) = lock(&self.writer).take() else {
            return Ok(());
        };
        // A failure to empty the log would go unnoticed in the close itself. Another process may still use the log; it
        // then has the duty.
        let purged = self.try_purge(&writer);
        let closed = writer.close().map_err(|(_, error)| Error::from(error));
        purged
            .and(closed)
            .map_err(|error| error.in_file(&self.path))
    }
}

/// A reading connection inside a transaction. Goes back to the others at the end.
pub(crate) struct Snapshot<'a> {
    database: &'a Database,
    /// `None` only while it is dropped.
    reader: Option<Connection>,
}

impl std::ops::Deref for Snapshot<'_> {
    type Target = Connection;

    #[expect(clippy::expect_used, reason = "only the drop takes it out")]
    fn deref(&self) -> &Connection {
        self.reader.as_ref().expect("a snapshot has a connection")
    }
}

impl Drop for Snapshot<'_> {
    fn drop(&mut self) {
        if let Some(reader) = self.reader.take()
            // One that is still inside of its transaction would keep the old content.
            && reader.execute_batch("ROLLBACK").is_ok()
        {
            self.database.put_back(reader);
        }
    }
}

fn write_with<T>(
    writer: &mut Connection,
    work: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    // Taking the write lock first means a busy store is waited for here and cannot fail halfway.
    let transaction = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Checked in every write and not only when a store is opened, because a process with another build may have the
    // file open as well.
    if !is_analysed_like_here(&transaction)? {
        index::rebuild(&transaction)?;
        typeahead::rebuild(&transaction)?;
        meta::set(&transaction, meta::ANALYSIS, text::fingerprint())?;
    }
    let result = work(&transaction)?;
    index::finish(&transaction)?;
    transaction.commit()?;
    Ok(result)
}

/// Whether the text index was written with the same analysis as this build has. An entry can only be removed by
/// repeating it exactly, so with another analysis a removal would damage the index.
fn is_analysed_like_here(connection: &Connection) -> Result<bool> {
    let stored: Option<String> = meta::get(connection, meta::ANALYSIS)?;
    Ok(stored.as_deref() == Some(text::fingerprint()))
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
    connection
        .pragma_update_and_check(None, "journal_size_limit", MAX_IDLE_LOG_BYTES, |_| Ok(()))?;
    words::attach(&connection)?;
    Ok(connection)
}

fn open_reader(path: &Path, busy_timeout: Duration) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    configure(&connection, busy_timeout)?;
    vocabulary::attach(&connection)?;
    Ok(connection)
}

fn configure(connection: &Connection, busy_timeout: Duration) -> Result<()> {
    connection.busy_timeout(busy_timeout)?;
    connection.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
    connection.pragma_update(None, "cache_size", -PAGE_CACHE_KIB)?;
    // The file may come from somewhere else. Its views and indexes cannot call functions with side effects then.
    connection.pragma_update(None, "trusted_schema", false)?;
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
                return Err(Error::storage(
                    StorageErrorKind::Other,
                    format!("the file system does not support WAL mode, SQLite chose {mode:?}"),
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
    match error {
        Error::Storage(cause) if cause.code() == Some(rusqlite::ErrorCode::NotADatabase) => {
            Error::NotAStore(path.to_owned())
        }
        error => error.in_file(path),
    }
}
