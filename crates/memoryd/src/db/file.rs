//! Creating files so that only their owner can read them and nobody sees them half written.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::lock;
use crate::{Error, Result};

/// Suffixes of the files SQLite keeps next to a database.
const COMPANIONS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// Held while a database file is created and closed again. On Unix, closing any handle of a file drops the locks this
/// process holds on it, so no other thread may open the same database in between.
static CREATION: Mutex<()> = Mutex::new(());

/// Creates an empty database file if there is none. SQLite would create it readable for everyone, and gives its
/// companions the mode of the database file.
pub(super) fn ensure(path: &Path) {
    let _guard = lock(&CREATION);
    // The usual failure is that the file exists. Any other one SQLite runs into as well, and describes better.
    let _ = create(path);
}

fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// A new file under a temporary name in the folder of its target. Removed when dropped before [`finish`](Self::finish).
pub(crate) struct Partial<'a> {
    path: PathBuf,
    target: &'a Path,
}

impl<'a> Partial<'a> {
    pub(crate) fn create(target: &'a Path) -> Result<Self> {
        check_free(target)?;
        let path = with_suffix(target, &format!(".partial-{}", std::process::id()));
        create(&path).map_err(|error| describe("cannot create", &path, &error))?;
        Ok(Self { path, target })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Gives the file its name. SQLite has written it through to the disk before.
    pub(crate) fn finish(self) -> Result<()> {
        check_free(self.target)?;
        fs::rename(&self.path, self.target)
            .map_err(|error| describe("cannot create", self.target, &error))
    }
}

impl Drop for Partial<'_> {
    fn drop(&mut self) {
        // After `finish` there is nothing left under these names.
        let _ = fs::remove_file(&self.path);
        for suffix in COMPANIONS {
            let _ = fs::remove_file(with_suffix(&self.path, suffix));
        }
    }
}

fn check_free(target: &Path) -> Result<()> {
    if target.try_exists()? {
        let error = io::Error::from(io::ErrorKind::AlreadyExists);
        return Err(describe("cannot create", target, &error));
    }
    Ok(())
}

fn describe(what: &str, path: &Path, error: &io::Error) -> Error {
    io::Error::new(error.kind(), format!("{what} {}: {error}", path.display())).into()
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
