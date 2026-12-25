//! Finding, listing and measuring the store.

use std::path::{Path, PathBuf};

use clap::Args;
use memoryd::{Filter, Options, Reference, Store};
use serde::Serialize;

use crate::failure::Failure;
use crate::input;
use crate::languages::{NewStore, compare};
use crate::models::{Before, Models};
use crate::output::Output;
use crate::render;

#[derive(Args)]
pub struct Location {
    /// The store file
    #[arg(
        long = "store",
        global = true,
        value_name = "FILE",
        env = "MEMORYD_STORE",
        hide_env_values = true,
        default_value = "./memory.db",
        display_order = 100
    )]
    path: PathBuf,
    /// Leave a store of an older version as it is, and fail, instead of upgrading it
    #[arg(long, global = true, display_order = 103)]
    no_upgrade: bool,
    #[command(flatten)]
    models: Models,
}

impl Location {
    pub fn models(&self) -> &Models {
        &self.models
    }

    pub fn into_models(self) -> Models {
        self.models
    }

    fn options(&self) -> Options {
        self.models.options().upgrade(!self.no_upgrade)
    }

    /// Opens a store that has to exist, so that a mistyped path is an error and not an empty store.
    pub fn open(&self) -> Result<Store, Failure> {
        self.open_other(&self.path)
    }

    /// The same for a store besides this one.
    pub fn open_other(&self, path: &Path) -> Result<Store, Failure> {
        exists(path)?;
        Ok(Store::open(path, self.options())?)
    }

    /// The same for a caller that must not write anything, not even to upgrade the store.
    pub fn open_read_only(&self) -> Result<Store, Failure> {
        exists(&self.path)?;
        Ok(Store::open(&self.path, self.options().upgrade(false))?)
    }

    pub fn open_or_create(&self, new: &NewStore) -> Result<Store, Failure> {
        let asked = new.asked()?;
        let mut options = self.options();
        if let Some((languages, _)) = &asked {
            options.languages.clone_from(languages);
        }
        let is_new = !self.path.exists();
        let store = Store::open(&self.path, options)?;
        if is_new {
            self.models.introduce(&store);
        }
        if let Some((languages, is_explicit)) = asked
            && let Err(failure) = compare(&store, &languages, is_explicit)
        {
            return close(store, Err(failure));
        }
        Ok(store)
    }

    pub fn import(&self, reader: impl std::io::BufRead) -> Result<Store, Failure> {
        Ok(Store::import(&self.path, reader, self.options())?)
    }

    /// Runs `work` on an existing store.
    pub fn with<T>(&self, work: impl FnOnce(&Store) -> Result<T, Failure>) -> Result<T, Failure> {
        let store = self.open()?;
        let result = work(&store);
        close(store, result)
    }

    /// Runs `work`, which stores something, on a store that is created if there is none.
    pub fn create_with<T>(
        &self,
        new: &NewStore,
        work: impl FnOnce(&Store) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.change(self.open_or_create(new)?, work)
    }

    /// Runs `work`, which changes something, on an existing store.
    pub fn change_with<T>(
        &self,
        work: impl FnOnce(&Store) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.change(self.open()?, work)
    }

    fn change<T>(
        &self,
        store: Store,
        work: impl FnOnce(&Store) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let before = Before::of(&store)?;
        let result = work(&store);
        // What was stored gets its vectors even when some of it was refused.
        self.models.keep_up(&store, &before);
        close(store, result)
    }

    /// The path as seen from anywhere, for messages.
    pub fn absolute(&self) -> PathBuf {
        std::path::absolute(&self.path).unwrap_or_else(|_| self.path.clone())
    }
}

fn exists(path: &Path) -> Result<(), Failure> {
    if !path.exists() {
        return Err(Failure::Failed(format!(
            "no store at {}; name one with --store or MEMORYD_STORE, or create it with `memoryd add`",
            path.display()
        )));
    }
    Ok(())
}

/// Closes the store after `result` was worked out with it. Its own error matters more than one from closing.
pub fn close<T>(store: Store, result: Result<T, Failure>) -> Result<T, Failure> {
    let closed = store.close();
    match result {
        Err(failure @ (Failure::Usage(_) | Failure::Failed(_))) => Err(failure),
        result => {
            closed?;
            result
        }
    }
}

/// Delete a document, a conversation or a single turn, and every fact found in it
#[derive(Args)]
pub struct Delete {
    /// Id of the source, as `memoryd sources` lists it
    #[arg(required_unless_present = "turn")]
    source: Option<String>,
    /// A single turn instead, as turn:<source>#<n>
    #[arg(long, value_name = "REF", value_parser = input::reference, conflicts_with = "source")]
    turn: Option<Reference>,
}

impl Delete {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| {
            let deleted = match (&self.turn, &self.source) {
                (Some(turn), _) => store.delete_turn(turn)?,
                (None, source) => store.delete_source(source.as_deref().unwrap_or_default())?,
            };
            output.one(&deleted, render::deleted)
        })
    }
}

/// List documents and conversations, most recently updated first
#[derive(Args)]
pub struct Sources {
    /// Only this collection; can be repeated
    #[arg(long = "collection", value_name = "NAME")]
    collections: Vec<String>,
    /// At most this many; all without it
    #[arg(long, value_name = "N")]
    limit: Option<usize>,
}

impl Sources {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        let filter = Filter::default().collections(self.collections);
        let limit = self.limit.unwrap_or(usize::MAX);
        location.with(|store| output.list(&store.sources(&filter, limit)?, render::sources))
    }
}

pub fn stats(location: &Location, output: Output) -> Result<(), Failure> {
    location.with(|store| output.one(&store.stats()?, render::stats))
}

/// Build or remove the index for `search --mode typeahead`
///
/// It makes the file up to a third larger, and storing text takes 1.5 to 3.5 times as long. Every write keeps it up to date.
#[derive(Args)]
pub struct Typeahead {
    /// on or off
    #[arg(value_parser = ["on", "off"])]
    state: String,
}

impl Typeahead {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| {
            store.set_typeahead(self.state == "on")?;
            output.one(&store.stats()?, render::stats)
        })
    }
}

#[derive(Serialize)]
struct Purged {
    purged: bool,
}

pub fn purge(location: &Location, output: Output) -> Result<(), Failure> {
    location.with(|store| {
        if !store.purge()? {
            return Err(Failure::Failed(
                "another process is still reading the store; purge again when it has finished"
                    .to_owned(),
            ));
        }
        output.one(&Purged { purged: true }, |_| {
            "deleted text is in none of the store's files\n".to_owned()
        })
    })
}
