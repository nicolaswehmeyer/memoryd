use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use clap::Args;
use memoryd::{Options, Store};

use crate::failure::Failure;
use crate::input::Input;
use crate::output::Output;
use crate::render;
use crate::store::{self, Location};

/// Write the whole store as JSON Lines
///
/// `memoryd import` reads it back with the same references. Prints the counts when it writes to a file.
#[derive(Args)]
pub struct Export {
    /// A new file; stdout without it
    file: Option<PathBuf>,
}

impl Export {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| match &self.file {
            Some(path) => {
                export_to(store, path)?;
                print_stats(store, output)
            }
            None => Ok(store.export(BufWriter::new(io::stdout().lock()))?),
        })
    }
}

fn export_to(store: &Store, path: &Path) -> Result<(), Failure> {
    // An existing file could be the only backup, or the store itself.
    let file = File::create_new(path).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => Failure::Failed(format!(
            "{} already exists; choose a new file",
            path.display()
        )),
        _ => Failure::file(path.display(), &error),
    })?;
    if let Err(error) = store.export(BufWriter::new(file)) {
        // The export error is the one to report; a rest that stays is recognised as incomplete by the import.
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

/// Create a store from an export
///
/// The store must be new or empty. Nothing is stored when the export is damaged or incomplete. Prints the counts.
#[derive(Args)]
pub struct Import {
    /// The export, or - for stdin
    file: PathBuf,
}

impl Import {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        let store = location.import(Input::open(&self.file)?.reader)?;
        let result = print_stats(&store, output);
        store::close(store, result)
    }
}

/// Copy the store to a new file while others use it
///
/// The copy is a store like any other: use it with --store. Copying the file itself can miss the last writes. Prints the
/// counts of the copy.
#[derive(Args)]
pub struct Backup {
    /// A new file
    file: PathBuf,
}

impl Backup {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| Ok(store.backup(&self.file)?))?;
        let copy = Store::open(&self.file, Options::default())?;
        let result = print_stats(&copy, output);
        store::close(copy, result)
    }
}

fn print_stats(store: &Store, output: Output) -> Result<(), Failure> {
    output.one(&store.stats()?, render::stats)
}
