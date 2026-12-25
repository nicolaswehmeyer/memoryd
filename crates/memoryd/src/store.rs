use std::fmt;
use std::io::{BufRead, Write};
use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

use crate::background::Writes;
use crate::calls::Calls;
use crate::conversations::{self, CheckedTurns, Others};
use crate::db::file::{Partial, with_suffix};
use crate::db::{self, Database, index, languages, meta, typeahead};
use crate::graph::{CheckedEntity, CheckedObservations};
use crate::redact::RedactionPass;
use crate::search::Volume;
use crate::sources::CheckedDocument;
use crate::text::{Tongues, asked_in};
use crate::vectors::{self, VectorCache};
use crate::{
    CollectionInfo, Context, Conversation, Deleted, Document, Edge, Embedder, Entity, EntityInfo,
    Error, Filter, Hint, HistoryEntry, Hit, Item, Language, Mention, NeighborQuery, Object,
    Observation, Observed, Options, Origin, PassageSizes, PassageVector, PendingHint,
    PendingVector, Query, Reference, RelationSpec, Rendering, Reranker, Result, SourceInfo,
    Statistics, Stats, Stored, StoredTurn, Turn, context, graph, hints, item, search, sources,
    transfer,
};

/// How long a deletion waits for readers before it leaves the deleted text in the log for later. Longer than a search
/// takes.
const DELETION_PATIENCE: Duration = Duration::from_millis(50);

/// A memory in one file.
///
/// Can be shared between threads: reads run side by side and see the last completed write, writes wait for each other.
/// Several processes may open the same file, as long as they run on the same machine. Every write is one transaction;
/// when it fails, nothing of it is stored.
///
/// While a store is open, its last writes are in a second file next to it with the suffix `-wal`, so a copy of the
/// database file alone can miss them. [`backup`](Self::backup) makes a complete copy at any time. After the last
/// [`close`](Self::close) or drop the store is a single file that can be copied and moved.
///
/// Within one process, use the file of an open store only through this library. A second copy of SQLite, such as the one
/// built into a language runtime, or code that reads the file itself, cancels the file locks when it closes the file and can
/// [corrupt it](https://www.sqlite.org/howtocorrupt.html#multiple_copies_of_sqlite_linked_into_the_same_application).
///
/// On Unix a new store can only be read and written by its owner. On Windows it gets the permissions of its folder.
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
/// let hits = store.search(Query::new("how often do we retry payments?"))?;
/// assert_eq!(hits[0].reference.to_string(), "doc:notes/retries.md#0");
/// assert!(store.search(Query::new("holiday schedule"))?.is_empty());
/// # Ok::<(), memoryd::Error>(())
/// ```
pub struct Store {
    pub(crate) database: Database,
    options: Options,
    vectors: VectorCache,
    pub(crate) calls: Calls,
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
    /// file; neither is changed. With [`Options::upgrade`] switched off a file from an older version is an
    /// [`Error::NeedsUpgrade`].
    ///
    /// Before a store is upgraded, stop the programs of the older version that have it open: they can still read it, but
    /// their writes fail from then on.
    pub fn open(path: impl AsRef<Path>, options: Options) -> Result<Self> {
        options.validate()?;
        Ok(Self {
            database: Database::open(path.as_ref(), &options)?,
            options,
            vectors: VectorCache::default(),
            calls: Calls::default(),
        })
    }

    /// Closes the store and reports what goes wrong. Dropping it does the same silently.
    ///
    /// Waits for the calls that are running, each of which ends with its real result. Every later call fails with
    /// [`Error::Closed`], except this one, which then does nothing. A model or a redaction hook that the store has called
    /// cannot close it and gets [`Error::CloseInCall`]. It must not wait for another thread that does.
    ///
    /// When no other process has the store open, everything is in the single database file afterwards.
    pub fn close(&self) -> Result<()> {
        self.calls.close()?;
        // Whoever waits for a write learns that there will be none.
        self.database.writes.interrupt();
        self.vectors.clear();
        self.database.close()
    }

    /// Writes a copy of the store as it is now to a new file, which [`open`](Self::open) opens like any other. Reads and
    /// writes go on meanwhile; what is written after the start is not in the copy.
    ///
    /// The file appears under its name when it is complete. Fails with [`Error::Io`] if there is a file already. While
    /// the backup runs, the write-ahead log cannot be emptied, so [`Deleted::purged`] is false for deletions.
    pub fn backup(&self, path: impl AsRef<Path>) -> Result<()> {
        let _call = self.calls.enter()?;
        let copy = Partial::create(path.as_ref())?;
        self.database.copy_to(copy.path())?;
        copy.finish()
    }

    /// Writes everything as JSON Lines, from one consistent snapshot. [`import`](Self::import) reads it back.
    pub fn export(&self, mut writer: impl Write) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| transfer::export(connection, &mut writer))
    }

    /// Creates a store from an export. References, times, languages and vectors stay the same.
    ///
    /// Fails with [`Error::NotEmpty`] if there is something in the store already, and with [`Error::Import`] if the
    /// export is damaged or incomplete. Nothing is imported then, and no file is left if there was none. The redaction of
    /// `options` applies.
    pub fn import(
        path: impl AsRef<Path>,
        mut reader: impl BufRead,
        options: Options,
    ) -> Result<Self> {
        let path = path.as_ref();
        if path.try_exists()? {
            let store = Self::open(path, options)?;
            store.fill(&mut reader)?;
            return Ok(store);
        }
        let file = Partial::create(path)?;
        let store = Self::open(file.path(), options.clone())?;
        store.fill(&mut reader)?;
        store.close()?;
        file.finish()?;
        Self::open(path, options)
    }

    fn fill(&self, reader: &mut dyn BufRead) -> Result<()> {
        self.database.write(|transaction| {
            let used: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM sources) OR EXISTS (SELECT 1 FROM entities) \
                 OR EXISTS (SELECT 1 FROM relations)",
                [],
                |row| row.get(0),
            )?;
            if used {
                return Err(Error::NotEmpty(self.database.path().to_owned()));
            }
            transfer::import(transaction, &self.options.redaction, reader)
        })
    }

    /// Counts and sizes.
    pub fn stats(&self) -> Result<Stats> {
        let _call = self.calls.enter()?;
        let path = self.database.path();
        let file_bytes = file_size(path) + file_size(&with_suffix(path, "-wal"));
        self.database.read(|connection| {
            let count = |sql: &str| -> Result<u64> {
                let count: i64 = connection.query_row(sql, [], |row| row.get(0))?;
                Ok(count.unsigned_abs())
            };
            Ok(Stats {
                documents: count("SELECT count(*) FROM sources WHERE kind = 'document'")?,
                conversations: count("SELECT count(*) FROM sources WHERE kind = 'conversation'")?,
                turns: count("SELECT count(*) FROM turns")?,
                passages: index::totals(connection)?.passages,
                entities: count("SELECT count(*) FROM entities")?,
                observations: count("SELECT count(*) FROM observations")?,
                edges: count("SELECT count(*) FROM edges")?,
                vectors: count("SELECT count(*) FROM vectors")?,
                hints: count("SELECT count(*) FROM hints")?,
                vector_model: meta::get(connection, meta::VECTOR_MODEL)?,
                vector_dimension: vectors::dimension(connection)?,
                vector_min_similarity: vectors::min_similarity(connection)?,
                languages: meta::languages(connection)?,
                detected: languages::passages(connection)?,
                typeahead: typeahead::is_on(connection)?,
                passage_sizes: meta::passage_sizes(connection)?,
                schema_version: db::SCHEMA_VERSION,
                file_bytes,
            })
        })
    }

    /// The languages that passages are told apart into: those of [`Options::languages`] when the store was created, until
    /// [`set_languages`](Self::set_languages) changed them. Mostly [`Language::Automatic`] alone. [`Stats::detected`] says which
    /// ones there are.
    pub fn languages(&self) -> Result<Vec<Language>> {
        let _call = self.calls.enter()?;
        self.database.read(meta::languages)
    }

    /// Changes the [languages](Options::languages), and builds the text index again if they differ.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidInput`] when [`Language::Automatic`] stands beside another one.
    pub fn set_languages(&self, languages: &[Language]) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database.write(|transaction| {
            let before = meta::languages(transaction)?;
            meta::set_languages(transaction, languages)?;
            if meta::languages(transaction)? != before {
                index::rebuild(transaction)?;
            }
            Ok(())
        })
    }

    /// Builds or removes the index that [`Mode::Typeahead`](crate::Mode::Typeahead) needs. It stays part of the file and up
    /// to date with every write. `docs/decisions.md` has what it adds to the size of a store and to the time to store.
    pub fn set_typeahead(&self, on: bool) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| typeahead::set(transaction, on))
    }

    /// Changes the sizes text is split into from now on. Stored passages stay as they are; storing a document again
    /// splits it anew.
    pub fn set_passage_sizes(&self, sizes: &PassageSizes) -> Result<()> {
        let _call = self.calls.enter()?;
        sizes.validate()?;
        self.database
            .write(|transaction| meta::set_passage_sizes(transaction, sizes))
    }

    /// Empties the write-ahead log, so that text deleted before is in none of the store's files. Needed only after a
    /// deletion with [`Deleted::purged`] false.
    ///
    /// Waits up to [`Options::busy_timeout`] for readers, without holding up other writers, and returns false when one
    /// was still reading at the end.
    pub fn purge(&self) -> Result<bool> {
        let _call = self.calls.enter()?;
        self.database.purge_patiently()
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
        let _call = self.calls.enter()?;
        let mut stored = self.put_documents(std::slice::from_ref(document))?;
        // One document gives one result.
        stored
            .pop()
            .ok_or_else(|| Error::invalid("document.id", "nothing was stored"))
    }

    /// Stores several documents like [`put_document`](Self::put_document), all or none. Faster than one call for each,
    /// because it is one transaction. Other writers wait until it is done.
    pub fn put_documents(&self, documents: &[Document]) -> Result<Vec<Stored>> {
        let _call = self.calls.enter()?;
        // Everything that needs no transaction comes first, so that other writers do not wait for it.
        let checked = documents
            .iter()
            .map(|document| CheckedDocument::new(&self.options.redaction, document))
            .collect::<Result<Vec<_>>>()?;
        let sizes = self.database.read(meta::passage_sizes)?;
        let split = |sizes: &PassageSizes| -> Vec<_> {
            let documents = checked.iter();
            documents.map(|document| document.passages(sizes)).collect()
        };
        let mut passages = split(&sizes);
        self.database.write(|transaction| {
            let current = meta::passage_sizes(transaction)?;
            if current != sizes {
                passages = split(&current);
            }
            let documents = checked.iter().zip(&passages);
            documents
                .map(|(document, passages)| sources::put_document(transaction, document, passages))
                .collect()
        })
    }

    /// Adds turns to the end of a conversation, creating it if needed.
    ///
    /// A turn with a time that is already stored with the same role, author and text is recognised and not added
    /// again, so a growing log can be passed as a whole each time. A turn with a [key](Turn::key) is recognised by that:
    /// when its content is another one, it is replaced and keeps its reference, and the text, the vector, the hints and the
    /// observations it had are gone. Turns without a time and without a key are always added.
    ///
    /// The author is searched along with the text, but his name alone does not make a turn a hit.
    ///
    /// ```
    /// # use memoryd::{Conversation, Options, Store, Turn};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// let conversation = Conversation::new("session-7").title("Planning").collection("heron");
    /// let turn = Turn::new("user", "Move the release to Thursday.")
    ///     .time("2026-03-02T09:00:00Z".parse()?);
    /// assert_eq!(store.put_turns(conversation, std::slice::from_ref(&turn))?.added, 1);
    /// assert_eq!(store.put_turns("session-7", &[turn])?.unchanged, 1);
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn put_turns(
        &self,
        conversation: impl Into<Conversation>,
        turns: &[Turn],
    ) -> Result<Stored> {
        self.write_turns(conversation.into(), turns, Others::Stay)
    }

    /// Makes a conversation consist of exactly these turns, creating it if needed. For a log that is kept elsewhere and
    /// was edited, shortened or rewritten there.
    ///
    /// Compares the turns in their order with the stored ones, by [key](Turn::key) where they have one and else by role,
    /// author, text and time, if one is given. What is the same keeps its reference, its vector, its hints and the
    /// observations made from it. A turn whose key is known gets its new content under the same reference; when the text
    /// is another one, what was derived from the old one goes. Stored turns that are not given are deleted.
    ///
    /// References say in which order turns came. So when a new turn stands before stored ones, those behind it are stored
    /// again under new references. A log that only grows, shrinks or changes in place never comes to that.
    ///
    /// ```
    /// # use memoryd::{Options, Store, Turn};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// let said = |key: &str, text: &str| Turn::new("user", text).key(key);
    /// store.put_turns("chat", &[said("a", "Tuesday works."), said("b", "Bring the maps.")])?;
    /// let edited = store.replace_turns("chat", &[said("a", "Friday works.")])?;
    /// assert_eq!((edited.changed, edited.removed), (1, 1));
    /// assert_eq!(store.turn("chat", "a")?.turn.text, "Friday works.");
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn replace_turns(
        &self,
        conversation: impl Into<Conversation>,
        turns: &[Turn],
    ) -> Result<Stored> {
        self.write_turns(conversation.into(), turns, Others::Go)
    }

    fn write_turns(
        &self,
        conversation: Conversation,
        turns: &[Turn],
        others: Others,
    ) -> Result<Stored> {
        let _call = self.calls.enter()?;
        let checked = CheckedTurns::new(&self.options.redaction, &conversation, turns)?;
        let sizes = self.database.read(meta::passage_sizes)?;
        let mut passages = checked.passages(&sizes);
        self.database.write(|transaction| {
            let current = meta::passage_sizes(transaction)?;
            if current != sizes {
                passages = checked.passages(&current);
            }
            conversations::put_turns(transaction, &checked, &passages, others)
        })
    }

    /// Deletes a document or conversation and everything derived from it: text, index entries, vectors, the
    /// observations made from it and the entities that only existed because of them.
    pub fn delete_source(&self, id: &str) -> Result<Deleted> {
        let _call = self.calls.enter()?;
        let deleted = self
            .database
            .write(|transaction| sources::delete(transaction, id))?;
        Ok(self.purge_after(deleted))
    }

    /// Deletes a single turn with everything derived from it, as [`delete_source`](Self::delete_source) does for a whole
    /// conversation. The other turns keep their references, and no later turn gets that of the deleted one. A
    /// conversation without turns stays until it is deleted itself.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidInput`](crate::Error::InvalidInput) for a reference that is not that of a turn. A passage cannot be
    /// deleted, because a document is stored as a whole.
    pub fn delete_turn(&self, reference: &Reference) -> Result<Deleted> {
        let _call = self.calls.enter()?;
        let deleted = self
            .database
            .write(|transaction| sources::delete_turn(transaction, reference))?;
        Ok(self.purge_after(deleted))
    }

    /// A whole document as it is stored, with [`Document::time`] set to its last change. Storing it again changes
    /// nothing.
    pub fn document(&self, id: &str) -> Result<Document> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| item::document(connection, id))
    }

    /// Every turn of a conversation in order.
    pub fn turns(&self, conversation: &str) -> Result<Vec<StoredTurn>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| item::turns(connection, conversation))
    }

    /// The turn that was stored with this [key](Turn::key).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`](crate::Error::NotFound) when the conversation does not exist or no turn has the key.
    pub fn turn(&self, conversation: &str, key: &str) -> Result<StoredTurn> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| conversations::turn_with_key(connection, conversation, key))
    }

    /// The document or conversation with this id.
    pub fn source(&self, id: &str) -> Result<SourceInfo> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| sources::info(connection, id))
    }

    /// The collections in use and how many documents and conversations each has, by name.
    pub fn collections(&self, filter: &Filter) -> Result<Vec<CollectionInfo>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| sources::collections(connection, filter))
    }

    /// Documents and conversations that pass the filter, most recently updated first. The time limits apply to
    /// [`SourceInfo::updated`].
    pub fn sources(&self, filter: &Filter, limit: usize) -> Result<Vec<SourceInfo>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| sources::list(connection, filter, &[], limit))
    }

    /// What was deleted is overwritten in the database file by the write itself; the log has to be emptied separately.
    /// The deletion has happened, so trouble with the log is no failure of it: `purge` reports that.
    fn purge_after(&self, deleted: Deleted) -> Deleted {
        let purged = self.database.purge_log(DELETION_PATIENCE).unwrap_or(false);
        Deleted { purged, ..deleted }
    }
}

/// Hints.
impl Store {
    /// Attaches [text that is searched and never returned](Hint) to passages, turns or sources, all or none. Replaces the
    /// hints a target has. Returns how many were not stored like this already.
    ///
    /// References and passages stay as they are. The hints of a passage or a turn go with its text: when the document is
    /// stored again with another text in this place, when the turn is replaced, or when it is deleted. Those of a source
    /// stay until the source is deleted.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`](crate::Error::NotFound) when a target does not exist, and
    /// [`Error::InvalidInput`](crate::Error::InvalidInput) for an entity, which has
    /// [aliases](crate::Entity::aliases) instead.
    pub fn put_hints(&self, hints: &[Hint]) -> Result<usize> {
        let _call = self.calls.enter()?;
        let hints = hints::check(&self.options.redaction, hints)?;
        let embedded = self.options.embed_hints;
        self.database
            .write(|transaction| hints::put(transaction, &hints, embedded))
    }

    /// Removes the hints of these targets, which are pending again then. Targets without hints are left alone.
    pub fn delete_hints(&self, targets: &[Origin]) -> Result<Deleted> {
        let _call = self.calls.enter()?;
        let embedded = self.options.embed_hints;
        let hints = self
            .database
            .write(|transaction| hints::delete(transaction, targets, embedded))?;
        Ok(self.purge_after(Deleted {
            hints,
            ..Deleted::default()
        }))
    }

    /// The hints of a passage, a turn or a source; `None` when it has none.
    pub fn hint(&self, target: &Origin) -> Result<Option<String>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| hints::get(connection, target))
    }

    /// Passages and turns without hints of their own that pass the filter, those of the oldest sources first. For a
    /// caller who writes hints in the background: ask for a few, store something for each, and go on until there are
    /// none.
    pub fn pending_hints(&self, filter: &Filter, limit: usize) -> Result<Vec<PendingHint>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| hints::pending(connection, filter, limit))
    }
}

/// Searching and reading.
impl Store {
    /// Searches documents, conversations and the graph together.
    ///
    /// Returns the best hits first, never more text than [`Query::budget`], and nothing when nothing is good enough. Takes
    /// a [`Query`] or just its text:
    ///
    /// ```
    /// # use memoryd::{Document, Options, Query, Store};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// # store.put_document(&Document::new("a", "The heron nests in March."))?;
    /// let hits = store.search("heron")?;
    /// assert_eq!(hits, store.search(Query::new("heron").limit(5))?);
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn search(&self, query: impl Into<Query>) -> Result<Vec<Hit>> {
        let _call = self.calls.enter()?;
        let query = query.into();
        self.database.read(|connection| {
            let volumes = [self.volume(None, connection)];
            search::search(&volumes, Statistics::default(), &query, None)
        })
    }

    /// Like [`search`](Self::search), with a model that puts the best passages into a new order.
    ///
    /// The reranker gets the query and the first `depth` passages that are good enough to be returned, in one call, and
    /// its scores alone decide their order. Everything behind them stays as it was, and so do entities. Then the budget is
    /// filled. A reranker finds nothing new: raise `depth` to let it look further down, at a cost in proportion. It runs
    /// while the search is reading, so a deletion meanwhile reports `purged: false`.
    ///
    /// # Errors
    ///
    /// [`Error::Model`](crate::Error::Model) when the reranker fails, or returns another number of scores than it got
    /// passages or one that is not a number.
    pub fn search_reranked(
        &self,
        query: impl Into<Query>,
        reranker: &dyn Reranker,
        depth: usize,
    ) -> Result<Vec<Hit>> {
        let _call = self.calls.enter()?;
        let query = query.into();
        self.database.read(|connection| {
            let volumes = [self.volume(None, connection)];
            let reranker = Some((reranker, depth));
            search::search(&volumes, Statistics::default(), &query, reranker)
        })
    }

    /// Searches and writes the hits as text for a prompt, see [`render`](Self::render). The budget of the query is that of
    /// the text, everything that is added to the hits included.
    pub fn context(&self, query: impl Into<Query>) -> Result<Context> {
        let _call = self.calls.enter()?;
        let query = query.into();
        let rendering = Rendering {
            budget: query.budget,
            ..Rendering::default()
        };
        self.render(self.search(query.for_context())?, &rendering)
    }

    /// Writes hits as text for a prompt.
    ///
    /// The hits stand below the conversation and the day, or the document, they come from, the oldest first. Each turn has
    /// its speaker. Where a turn says something like `last week`, the days it means follow in brackets, counted from the
    /// day it was said; words that can mean different days are left as they are. The stored text is not changed.
    ///
    /// ```
    /// # use memoryd::{Conversation, Options, Rendering, Store, Turn};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// let turns = [
    ///     Turn::new("user", "Is that a new boat?").author("Olin").time("2026-05-20T10:00:00Z".parse()?),
    ///     Turn::new("user", "Repainted the hull last week.").author("Mira").time("2026-05-20T10:01:00Z".parse()?),
    /// ];
    /// store.put_turns(Conversation::new("c-7").title("Coffee"), &turns)?;
    /// let hits = store.search("What did Mira do to the hull?")?;
    /// let context = store.render(hits, &Rendering::default())?;
    /// assert_eq!(
    ///     context.text,
    ///     "## Coffee, Wednesday, 2026-05-20\n\
    ///      Olin: Is that a new boat?\n\
    ///      Mira: Repainted the hull last week [2026-05-11 to 2026-05-19]."
    /// );
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    ///
    /// The hits are taken in their order until the budget is used up, and the last one is cut at a sentence end. So search
    /// with [`Query::for_context`] before this, or call [`context`](Self::context), which does both.
    pub fn render(&self, hits: Vec<Hit>, rendering: &Rendering) -> Result<Context> {
        let _call = self.calls.enter()?;
        Ok(context::render(hits, self.present()?, rendering))
    }

    /// How any of its passages is written.
    pub(crate) fn present(&self) -> Result<Tongues> {
        self.database.read(languages::present)
    }

    pub(crate) fn writes(&self) -> &Writes {
        &self.database.writes
    }

    /// The store as a search sees it, through a connection with a snapshot.
    pub(crate) fn volume<'a>(
        &'a self,
        name: Option<&'a str>,
        connection: &'a Connection,
    ) -> Volume<'a> {
        Volume {
            name,
            connection,
            tuning: &self.options.tuning,
            cache: &self.vectors,
        }
    }

    /// The item with this reference and its neighbours.
    pub fn open_item(&self, reference: &Reference) -> Result<Item> {
        let _call = self.calls.enter()?;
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
    /// Embed [`PendingVector::text_to_embed`], which has the author of a turn in front of what they said. In
    /// [`Mode::Ask`](crate::Mode::Ask) the nearest passages are then found without a word in common. A strict search finds
    /// nothing by its vector alone until somebody says how similar is similar enough, see
    /// [`set_min_similarity`](Self::set_min_similarity).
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
    ///         .map(|passage| {
    ///             let vector = embed(&passage.text_to_embed());
    ///             PassageVector::new(passage.reference, vector).part(passage.part)
    ///         })
    ///         .collect();
    ///     store.put_vectors("my-model", &vectors)?;
    /// }
    /// let query = "a bird in spring";
    /// let hits = store.search(Query::new(query).vector(embed(query)))?;
    /// # assert_eq!(hits.len(), 1);
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn put_vectors(&self, model: &str, vectors: &[PassageVector]) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| vectors::put(transaction, model, vectors))
    }

    /// The model the stored vectors come from; `None` while there are none.
    pub fn vector_model(&self) -> Result<Option<String>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| meta::get(connection, meta::VECTOR_MODEL))
    }

    /// Records the cosine similarity from which a vector alone is enough in [`Mode::Inject`](crate::Mode::Inject), for
    /// queries that do not say it themselves. `None` removes it; then only words and facts are enough there.
    ///
    /// The value belongs to the embedding model: unrelated texts have a similarity of 0.1 with one and 0.7 with another.
    /// Choose it so that questions the store knows nothing about stay below it. It is kept with the vectors, exported with
    /// them, and forgotten with the last one.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidInput`](crate::Error::InvalidInput) for a value that is not finite, and in a store without vectors.
    pub fn set_min_similarity(&self, similarity: Option<f64>) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| vectors::set_min_similarity(transaction, similarity))
    }

    /// The vectors of texts that were handed out as pending. Returns how many were stored.
    pub(crate) fn put_embedded(
        &self,
        embedder: &dyn Embedder,
        embedded: Vec<(PendingVector, Vec<f32>)>,
    ) -> Result<usize> {
        // Asked for before the write begins, because it is code of the caller.
        let (model, similarity) = (embedder.model(), embedder.min_similarity());
        let hints = self.options.embed_hints;
        self.database.write(|transaction| {
            let count = vectors::put_embedded(transaction, model, embedded, hints)?;
            if count > 0 && similarity.is_some() && vectors::min_similarity(transaction)?.is_none()
            {
                vectors::set_min_similarity(transaction, similarity)?;
            }
            Ok(count)
        })
    }

    /// Passages that have no vector yet, oldest first. A passage is also listed when it has one and what was embedded has
    /// changed since: the author of a turn, or its hints with [`Options::embed_hints`].
    pub fn pending_vectors(&self, limit: usize) -> Result<Vec<PendingVector>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| vectors::pending(connection, limit, self.options.embed_hints))
    }

    /// Removes all vectors, for example to change the model. Returns how many there were.
    pub fn clear_vectors(&self) -> Result<usize> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| vectors::clear(transaction))
    }
}

/// The knowledge graph.
impl Store {
    /// Stores an entity, replacing name, kind, aliases and attributes of the one with the same id.
    pub fn put_entity(&self, entity: &Entity) -> Result<()> {
        let _call = self.calls.enter()?;
        let checked = CheckedEntity::new(&self.options.redaction, entity)?;
        self.database
            .write(|transaction| graph::put_entity(transaction, &checked, true))
    }

    /// Stores observations and updates the edges that follow from them. All or none are stored.
    ///
    /// ```
    /// # use memoryd::{Object, Observation, Options, RelationSpec, Store};
    /// # let directory = tempfile::tempdir().unwrap();
    /// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
    /// store.declare_relation(&RelationSpec::state("lives_in"))?;
    /// for (city, time) in [("Port Ellery", "2024-05-01T00:00:00Z"), ("Quillhaven", "2026-02-01T00:00:00Z")] {
    ///     let observation = Observation::new("person:mira", "lives_in", Object::value(city));
    ///     store.observe(&[observation.at(time.parse()?)])?;
    /// }
    /// let history = store.history("person:mira", "lives_in")?;
    /// assert_eq!(history[0].edge.valid_to, Some(history[1].edge.valid_from));
    /// # Ok::<(), memoryd::Error>(())
    /// ```
    pub fn observe(&self, observations: &[Observation]) -> Result<Observed> {
        let _call = self.calls.enter()?;
        let checked = CheckedObservations::new(&self.options.redaction, observations)?;
        self.database
            .write(|transaction| graph::observe(transaction, &checked))
    }

    /// Declares what a relation means. Applies to existing observations too. A relation that was never declared is an
    /// event with a half-life of one year.
    pub fn declare_relation(&self, spec: &RelationSpec) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| graph::declare_relation(transaction, spec))
    }

    /// The declared relations by name.
    pub fn relations(&self) -> Result<Vec<RelationSpec>> {
        let _call = self.calls.enter()?;
        self.database.read(graph::declared_specs)
    }

    /// The entity with this id, or the one it was merged into.
    pub fn entity(&self, id: &str) -> Result<EntityInfo> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| graph::entity(connection, id))
    }

    /// Entities in the order of their ids, starting behind the id `after`. For the next page pass the last id of this
    /// one. Merged entities are part of the one they were merged into.
    pub fn entities(&self, after: Option<&str>, limit: usize) -> Result<Vec<EntityInfo>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| graph::list(connection, after, limit))
    }

    /// Entities with a name or alias that has a word starting with the query; exact names first.
    pub fn find_entities(&self, query: &str, limit: usize) -> Result<Vec<EntityInfo>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| graph::find_entities(connection, query, limit))
    }

    /// Entities named in a text. Compares words without case and accents; no model is involved.
    pub fn link(&self, text: &str) -> Result<Vec<Mention>> {
        let _call = self.calls.enter()?;
        self.database.read(|connection| {
            let asked = asked_in(text, languages::present(connection)?);
            graph::mentions(connection, text, &asked.languages())
        })
    }

    /// The facts about an entity, as subject or object, that hold at a time. The strongest come first.
    pub fn neighbors(&self, entity: &str, query: &NeighborQuery) -> Result<Vec<Edge>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| graph::neighbors(connection, entity, query))
    }

    /// Everything a relation of an entity went through, oldest first, with the observations behind it.
    pub fn history(&self, subject: &str, relation: &str) -> Result<Vec<HistoryEntry>> {
        let _call = self.calls.enter()?;
        self.database
            .read(|connection| graph::history(connection, subject, relation))
    }

    /// Declares two entities to be the same. `duplicate` lives on in `keep`: its names link to it and its facts count
    /// for it. [`unmerge`](Self::unmerge) takes it back.
    pub fn merge(&self, keep: &str, duplicate: &str) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| graph::merge(transaction, keep, duplicate))
    }

    /// Makes a merged entity independent again, with the facts that were observed for it.
    pub fn unmerge(&self, duplicate: &str) -> Result<()> {
        let _call = self.calls.enter()?;
        self.database
            .write(|transaction| graph::unmerge(transaction, duplicate))
    }

    /// Deletes one observation, and with it the entities that only existed because of it. What the others say about the
    /// same fact stays, and a state that this one had ended goes on.
    ///
    /// The observation has to be the stored one in every field, as [`history`](Self::history) returns it.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`](crate::Error::NotFound) when none is stored exactly like this, and
    /// [`Error::InvalidInput`](crate::Error::InvalidInput) when it has no time.
    pub fn delete_observation(&self, observation: &Observation) -> Result<Deleted> {
        let _call = self.calls.enter()?;
        let value = match &observation.object {
            Object::Entity(_) => None,
            Object::Value(text) => Some(RedactionPass::new(&self.options.redaction).text(text)?),
        };
        let deleted = self.database.write(|transaction| {
            let facts = graph::delete_observation(transaction, observation, value.as_deref())?;
            Ok(Deleted {
                observations: facts.observations,
                entities: facts.entities,
                ..Deleted::default()
            })
        })?;
        Ok(self.purge_after(deleted))
    }

    /// Deletes an entity, everything merged into it and every observation about them. Text that names it stays; delete
    /// its source to remove that.
    pub fn delete_entity(&self, id: &str) -> Result<Deleted> {
        let _call = self.calls.enter()?;
        let deleted = self
            .database
            .write(|transaction| graph::delete_entity(transaction, id))?;
        Ok(self.purge_after(deleted))
    }
}

fn file_size(path: &Path) -> u64 {
    // A missing log is an empty log.
    std::fs::metadata(path).map_or(0, |metadata| metadata.len())
}
