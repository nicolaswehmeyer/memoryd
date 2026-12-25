use std::path::PathBuf;

use clap::{Args, Subcommand};
use memoryd::{Filter, Hint, ItemKind, Origin};
use serde::Serialize;

use crate::failure::Failure;
use crate::input::{self, Input};
use crate::output::Output;
use crate::render;
use crate::store::Location;

#[derive(Subcommand)]
pub enum Hints {
    Put(Put),
    Pending(Pending),
    Delete(Delete),
}

/// Attach words to items, by which a search finds them
///
/// Each line is {"target", "text"}. The target is {"item": "<reference>"} or {"source": "<id>"}, and the text any words
/// the item does not have itself. It is searched and never shown. An empty text says that there is nothing to add.
#[derive(Args)]
pub struct Put {
    /// JSON Lines, or - for stdin
    file: PathBuf,
}

/// List passages and turns without hints, the oldest sources first
///
/// With --json one line for each, with its text, for a program that writes hints.
#[derive(Args)]
pub struct Pending {
    /// Only this kind; can be repeated
    #[arg(long = "kind", value_name = "KIND", value_parser = input::one_of::<ItemKind>(&["document", "turn"]))]
    kinds: Vec<ItemKind>,
    /// Only this collection; can be repeated
    #[arg(long = "collection", value_name = "NAME")]
    collections: Vec<String>,
    /// At most this many
    #[arg(long, value_name = "N", default_value_t = 100)]
    limit: usize,
}

/// Remove the hints of items or sources
#[derive(Args)]
pub struct Delete {
    /// A reference, or the id of a source for those of the source as a whole
    #[arg(required = true, value_name = "REF")]
    targets: Vec<String>,
}

#[derive(Serialize)]
struct Written {
    changed: usize,
}

impl Hints {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        match self {
            Self::Put(put) => {
                let hints: Vec<Hint> = Input::open(&put.file)?.json_lines()?;
                location.with(|store| {
                    let changed = store.put_hints(&hints)?;
                    output.one(&Written { changed }, |done| {
                        format!("{} new or changed\n", render::count(done.changed, "hint"))
                    })
                })
            }
            Self::Pending(pending) => {
                let filter = Filter::default()
                    .kinds(pending.kinds)
                    .collections(pending.collections);
                location.with(|store| {
                    output.list(
                        &store.pending_hints(&filter, pending.limit)?,
                        render::pending_hints,
                    )
                })
            }
            Self::Delete(delete) => {
                let targets = delete.targets.iter().map(|target| input::origin(target));
                let targets: Vec<Origin> = targets.collect();
                location.with(|store| output.one(&store.delete_hints(&targets)?, render::deleted))
            }
        }
    }
}
