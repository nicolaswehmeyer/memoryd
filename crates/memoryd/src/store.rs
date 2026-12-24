use std::fmt;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use crate::db::{self, Database, index, meta};
use crate::vectors::{self, VectorCache};
use crate::{
    Conversation, Deleted, Document, Edge, Entity, EntityInfo, Error, Filter, HistoryEntry, Hit,
    Item, Language, Mention, NeighborQuery, Observation, Observed, Options, PassageVector,
    PendingVector, Query, Reference, RelationSpec, Result, SourceInfo, Stats, Stored, Turn, graph,
    item, search, sources, transfer,
};

/// A memory in one file.
///
/// Can be shared between threads: reads run side by side and see the last completed write, writes wait for each other.
/// Several processes may open the same file, as long as they run on the same machine. Every write is one transaction;
/// when it fails, nothing of it is stored.
///
/// ```
/// use memoryd::{Document, Options, Query, Store, Turn};
///
/// # let directory = tempfile::tempdir().unwrap();
/// # let path = directory.path().join("memory.db");
/// let store = Store::open(&path, Options::default())?;
/// store.put_document(&Document::new(
///     "notes/retries.md",
///     "# Retries\n\nPayments are retried three times with a growing delay.",
/// ))?;
/// store.put_turns("standup-12", &[Turn::new("user", "The invoice export is slow again.")])?;
///
/// let hits = store.search(&Query::new("how often do we retry payments?"))?;
/// assert_eq!(hits[0].reference.to_string(), "doc:notes/retries.md#0");
/// assert!(store.search(&Query::new("holiday schedule"))?.is_empty());
/// # Ok::<(), memoryd::Error>(())
/// ```
pub struct Store {
    pub(crate) database: Database,
    options: Options,
    vectors: VectorCache,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("path", &self.database.path())
            .finish_non_exhaustive()
    }
}

/// Opening, moving and measuring a store.
impl Store {
    /// Opens the store at `path`, creating it if there is no file and upgrading it if it is from an older version.
    ///
    /// Fails with [`Error::NewerSchema`] for a file from a newer version and with [`Error::NotAStore`] for any other
    /// file; neither is changed.
    pub fn open(path: impl AsRef<Path>, options: Options) -> Result<Self> {
        options.validate()?;
        Ok(Self {
            database: Database::open(path.as_ref(), options.busy_timeout, &options.languages)?,
            options,
            vectors: VectorCache::default(),
        })
    }

    /// Writes everything as JSON Lines, from one consistent snapshot. [`import`](Self::import) reads it back.
    pub fn export(&self, mut writer: impl Write) -> Result<()> {
        self.database
            .read(|connection| transfer::export(connection, &mut writer))
    }

    /// Creates a store from an export. References, times, languages and vectors stay the same.
    ///
    /// Fails with [`Error::NotEmpty`] if there is something in the store already, and with [`Error::Import`] if the
    /// export is damaged or incomplete; the store is then empty. The redaction of `options` applies.
    pub fn import(
        path: impl AsRef<Path>,
        mut reader: impl BufRead,
        options: Options,
    ) -> Result<Self> {
        let store = Self::open(path, options)?;
        store.database.write(|transaction| {
            let used: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM sources) OR EXISTS (SELECT 1 FROM entities) \
                 OR EXISTS (SELECT 1 FROM relations)",
                [],
                |row| row.get(0),
            )?;
            if used {
                return Err(Error::NotEmpty(store.database.path().to_owned()));
            }
            transfer::import(transaction, &store.options.redaction, &mut reader)
        })?;
        Ok(store)
    }

    /// Counts and sizes.
    pub fn stats(&self) -> Result<Stats> {
        let file_bytes =
            file_size(self.database.path()) + file_size(&log_path(self.database.path()));
        self.database.read(|connection| {
            let count = |sql: &str| -> Result<u64> {
                let count: i64 = connection.query_row(sql, [], |row| row.get(0))?;
                Ok(count.unsigned_abs())
            };
            Ok(Stats {
                documents: count("SELECT count(*) FROM sources WHERE kind = 'document'")?,
                conversations: count("SELECT count(*) FROM sources WHERE kind = 'conversation'")?,
                turns: count("SELECT count(*) FROM turns")?,
                passages: count("SELECT count(*) FROM passages")?,
                entities: count("SELECT count(*) FROM entities")?,
                observations: count("SELECT count(*) FROM observations")?,
                edges: count("SELECT count(*) FROM edges")?,
                vectors: count("SELECT count(*) FROM vectors")?,
                vector_model: meta::get(connection, meta::VECTOR_MODEL)?,
                vector_dimension: vectors::dimension(connection)?,
                languages: meta::languages(connection)?,
                schema_version: db::SCHEMA_VERSION,
                file_bytes,
            })
        })
    }

    /// Changes the languages whose stemming and stop words apply, and builds the text index again if they differ.
    pub fn set_languages(&self, languages: &[Language]) -> Result<()> {
        self.database.write(|transaction| {
            let before = meta::languages(transaction)?;
            meta::set_languages(transaction, languages)?;
            if meta::languages(transaction)? != before {
                index::rebuild(transaction)?;
            }
            Ok(())
        })
    }
}

/// Documents and conversations.
impl Store {
    /// Stores a document, replacing the one with the same id.
    ///
    /// Passages that did not change keep their reference, their vector and the observations made from them; the others
    /// are removed with everything derived from them. Storing the same document twice changes nothing.
    ///
    /// The replaced text can stay in the write-ahead log for a while. To be sure that it is gone from the disk, use
    /// [`delete_source`](Self::delete_source) first.
    pub fn put_document(&self, document: &Document) -> Result<Stored> {
        self.database
            .write(|transaction| sources::put_document(transaction, &self.options, document))
    }

    /// Adds turns to the end of a conversation, creating it if needed.
    ///
    /// A turn with a time that is already stored with the same role, author and text is recognised and not added
    /// again, so a growing log can be passed as a whole each time. Turns without a time are always added.
    ///
    /// ```
    /// # use memoryd::{Conversation, Options, Store, Turn};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// let conversation = Conversation {
    ///     title: Some("Planning".into()),
    ///     collection: Some("heron".into()),
    ///     ..Conversation::from("session-7")
    /// };
    /// let turn = Turn {
    ///     time: Some("2026-03-02T09:00:00Z".parse()?),
    ///     ..Turn::new("user", "Move the release to Thursday.")
    /// };
    /// assert_eq!(store.put_turns(conversation, std::slice::from_ref(&turn))?.added, 1);
    /// assert_eq!(store.put_turns("session-7", &[turn])?.unchanged, 1);
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn put_turns(
        &self,
        conversation: impl Into<Conversation>,
        turns: &[Turn],
    ) -> Result<Stored> {
        let conversation = conversation.into();
        self.database.write(|transaction| {
            sources::put_turns(transaction, &self.options, &conversation, turns)
        })
    }

    /// Deletes a document or conversation and everything derived from it: text, index entries, vectors, the
    /// observations made from it and the entities that only existed because of them.
    pub fn delete_source(&self, id: &str) -> Result<Deleted> {
        let deleted = self
            .database
            .write(|transaction| sources::delete(transaction, id))?;
        self.purge(deleted)
    }

    /// The document or conversation with this id.
    pub fn source(&self, id: &str) -> Result<SourceInfo> {
        self.database
            .read(|connection| sources::info(connection, id))
    }

    /// Documents and conversations that pass the filter, most recently updated first. The time limits apply to
    /// [`SourceInfo::updated`].
    pub fn sources(&self, filter: &Filter, limit: usize) -> Result<Vec<SourceInfo>> {
        self.database
            .read(|connection| sources::list(connection, filter, limit))
    }

    /// What was deleted is overwritten in the database file by the write itself; the log has to be emptied separately.
    fn purge(&self, deleted: Deleted) -> Result<Deleted> {
        let purged = match self.database.purge_log() {
            Err(Error::Busy) => false,
            result => result?,
        };
        Ok(Deleted { purged, ..deleted })
    }
}

/// Searching and reading.
impl Store {
    /// Searches documents, conversations and the graph together.
    ///
    /// Returns the best hits first, never more text than [`Query::budget`], and nothing when nothing is good enough.
    pub fn search(&self, query: &Query) -> Result<Vec<Hit>> {
        self.database.read(|connection| {
            search::search(connection, &self.options.tuning, &self.vectors, query)
        })
    }

    /// The item with this reference and its neighbours.
    pub fn open_item(&self, reference: &Reference) -> Result<Item> {
        self.database
            .read(|connection| item::open(connection, reference))
    }
}

/// Vectors.
impl Store {
    /// Stores vectors for passages, replacing the ones they have.
    ///
    /// The first call decides model and dimension; [`clear_vectors`](Self::clear_vectors) allows others again. All
    /// vectors are kept in memory from the first search with a vector on, 4 bytes per dimension and passage.
    ///
    /// ```
    /// # use memoryd::{Document, Options, PassageVector, Query, Store};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// # store.put_document(&Document::new("a", "The heron nests in March."))?;
    /// # let embed = |text: &str| vec![text.len() as f32, 1.0];
    /// loop {
    ///     let pending = store.pending_vectors(100)?;
    ///     if pending.is_empty() {
    ///         break;
    ///     }
    ///     let vectors: Vec<_> = pending
    ///         .into_iter()
    ///         .map(|passage| PassageVector {
    ///             vector: embed(&passage.text),
    ///             reference: passage.reference,
    ///             part: passage.part,
    ///         })
    ///         .collect();
    ///     store.put_vectors("my-model", &vectors)?;
    /// }
    /// let query = "a bird in spring";
    /// let hits = store.search(&Query::new(query).vector(embed(query)))?;
    /// # assert_eq!(hits.len(), 1);
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn put_vectors(&self, model: &str, vectors: &[PassageVector]) -> Result<()> {
        self.database
            .write(|transaction| vectors::put(transaction, model, vectors))
    }

    /// Passages that have no vector yet, oldest first.
    pub fn pending_vectors(&self, limit: usize) -> Result<Vec<PendingVector>> {
        self.database
            .read(|connection| vectors::pending(connection, limit))
    }

    /// Removes all vectors, for example to change the model. Returns how many there were.
    pub fn clear_vectors(&self) -> Result<usize> {
        self.database
            .write(|transaction| vectors::clear(transaction))
    }
}

/// The knowledge graph.
impl Store {
    /// Stores an entity, replacing name, kind, aliases and attributes of the one with the same id.
    pub fn put_entity(&self, entity: &Entity) -> Result<()> {
        self.database.write(|transaction| {
            graph::put_entity(transaction, &self.options.redaction, entity, true)
        })
    }

    /// Stores observations and updates the edges that follow from them. All or none are stored.
    ///
    /// ```
    /// # use memoryd::{Object, Observation, Options, RelationSpec, Store};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// store.declare_relation(&RelationSpec::state("lives_in"))?;
    /// for (city, time) in [("Port Ellery", "2024-05-01T00:00:00Z"), ("Quillhaven", "2026-02-01T00:00:00Z")] {
    ///     store.observe(&[Observation {
    ///         at: Some(time.parse()?),
    ///         ..Observation::new("person:mira", "lives_in", Object::value(city))
    ///     }])?;
    /// }
    /// let history = store.history("person:mira", "lives_in")?;
    /// assert_eq!(history[0].edge.valid_to, Some(history[1].edge.valid_from));
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn observe(&self, observations: &[Observation]) -> Result<Observed> {
        self.database
            .write(|transaction| graph::observe(transaction, &self.options.redaction, observations))
    }

    /// Declares what a relation means. Applies to existing observations too. A relation that was never declared is an
    /// event with a half-life of one year.
    pub fn declare_relation(&self, spec: &RelationSpec) -> Result<()> {
        self.database
            .write(|transaction| graph::declare_relation(transaction, spec))
    }

    /// The declared relations by name.
    pub fn relations(&self) -> Result<Vec<RelationSpec>> {
        self.database.read(graph::declared_specs)
    }

    /// The entity with this id, or the one it was merged into.
    pub fn entity(&self, id: &str) -> Result<EntityInfo> {
        self.database
            .read(|connection| graph::entity(connection, id))
    }

    /// Entities with a name or alias that has a word starting with the query; exact names first.
    pub fn find_entities(&self, query: &str, limit: usize) -> Result<Vec<EntityInfo>> {
        self.database
            .read(|connection| graph::find_entities(connection, query, limit))
    }

    /// Entities named in a text. Compares words without case and accents; no model is involved.
    pub fn link(&self, text: &str) -> Result<Vec<Mention>> {
        self.database
            .read(|connection| graph::mentions(connection, text, &meta::languages(connection)?))
    }

    /// The facts about an entity, as subject or object, that hold at a time. The strongest come first.
    pub fn neighbors(&self, entity: &str, query: &NeighborQuery) -> Result<Vec<Edge>> {
        self.database
            .read(|connection| graph::neighbors(connection, entity, query))
    }

    /// Everything a relation of an entity went through, oldest first, with the observations behind it.
    pub fn history(&self, subject: &str, relation: &str) -> Result<Vec<HistoryEntry>> {
        self.database
            .read(|connection| graph::history(connection, subject, relation))
    }

    /// Declares two entities to be the same. `duplicate` lives on in `keep`: its names link to it and its facts count
    /// for it. [`unmerge`](Self::unmerge) takes it back.
    pub fn merge(&self, keep: &str, duplicate: &str) -> Result<()> {
        self.database
            .write(|transaction| graph::merge(transaction, keep, duplicate))
    }

    /// Makes a merged entity independent again, with the facts that were observed for it.
    pub fn unmerge(&self, duplicate: &str) -> Result<()> {
        self.database
            .write(|transaction| graph::unmerge(transaction, duplicate))
    }

    /// Deletes an entity, everything merged into it and every observation about them. Text that names it stays; delete
    /// its source to remove that.
    pub fn delete_entity(&self, id: &str) -> Result<Deleted> {
        let deleted = self
            .database
            .write(|transaction| graph::delete_entity(transaction, id))?;
        self.purge(deleted)
    }
}

fn file_size(path: &Path) -> u64 {
    // A missing log is an empty log.
    std::fs::metadata(path).map_or(0, |metadata| metadata.len())
}

fn log_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-wal");
    name.into()
}
