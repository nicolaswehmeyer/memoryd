use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Write};

use memoryd::{Conversation as Target, Error};
use napi::Env;
use napi::bindgen_prelude::{Either, Function, Object, Unknown};
use napi_derive::napi;

use crate::call::{Promised, now, promise};
use crate::model::{JsEmbedder, JsReranker, RerankArguments, promise_from_thread};
use crate::open::{Call, Handle, Open};
use crate::types::graph::{
    Edge, Entity, EntityInfo, HistoryEntry, Mention, NeighborQuery, Observation, Observed, Origin,
    RelationSpec,
};
use crate::types::hint::{Hint, PendingHint};
use crate::types::item::{Item, StoredTurn};
use crate::types::options::{self, Options, PassageSizes};
use crate::types::search::{self, Context, Filter, Hit, Query, Rendering};
use crate::types::source::{
    CollectionInfo, Conversation, Deleted, Document, SourceInfo, Stats, Stored, Turn,
};
use crate::types::vector::{PassageVector, PendingVector};
use crate::types::{self, all, try_all};
use crate::value::Json;

/// A memory in one file.
///
/// Every method returns a promise and does its work outside the event loop. The same method with the suffix `Sync`
/// blocks until it is done, for scripts and start-up code. Reads run side by side and see the last completed write,
/// writes wait for each other. Several processes may open the same file, as long as they run on the same machine. Every
/// write is one transaction; when it fails, nothing of it is stored.
///
/// While a store is open, its last writes are in a second file next to it with the suffix `-wal`. `backup` makes a
/// complete copy at any time; after the last `close` the store is a single file that can be copied and moved.
///
/// Within one process, use the file of an open store only through this package. Another SQLite, such as `node:sqlite`
/// or `better-sqlite3`, or code that reads the file itself, cancels the file locks when it closes the file and can
/// corrupt it. Other processes may read the file with any SQLite.
///
/// Failures are thrown as `MemorydError`.
#[napi]
pub struct Store {
    handle: Handle,
    /// The redaction is a JavaScript function, which cannot run while a call blocks the JavaScript thread.
    redacts_in_js: bool,
}

/// Opening and closing a store.
#[napi]
impl Store {
    /// Opens the store at `path`, creating it if there is no file and upgrading it if it is from an older version.
    ///
    /// Fails with `NEWER_SCHEMA` for a file from a newer version and with `NOT_A_STORE` for any other file; neither is
    /// changed. A version that is older than an upgraded file refuses it from then on.
    #[napi(ts_return_type = "Promise<Store>")]
    pub fn open(path: String, options: Option<Options>) -> Promised<Store> {
        promise(move || Self::create(options, |options| memoryd::Store::open(path, options)))
    }

    /// Like `open`, but blocks the event loop.
    #[napi]
    pub fn open_sync(env: Env, path: String, options: Option<Options>) -> napi::Result<Store> {
        now(&env, || {
            Self::create(options, |options| memoryd::Store::open(path, options))
        })
    }

    /// Creates a store at `path` from the export in `file`. References, times, languages and vectors stay the same.
    ///
    /// Fails with `NOT_EMPTY` if there is something in the store already, and with `IMPORT` if the export is damaged or
    /// incomplete. Nothing is imported then. The redaction of `options` applies.
    #[napi(ts_return_type = "Promise<Store>")]
    pub fn import(path: String, file: String, options: Option<Options>) -> Promised<Store> {
        promise(move || Self::create(options, |options| import(&path, &file, options)))
    }

    /// Like `import`, but blocks the event loop.
    #[napi]
    pub fn import_sync(
        env: Env,
        path: String,
        file: String,
        options: Option<Options>,
    ) -> napi::Result<Store> {
        now(&env, || {
            if redacts_in_js(options.as_ref()) {
                return Err(would_deadlock());
            }
            Self::create(options, |options| import(&path, &file, options))
        })
    }

    /// Closes the store and reports what goes wrong. Waits for the calls that were made before, each of which ends with
    /// its real result; any other call fails with `CLOSED` from now on. An `EmbeddingWorker` of the store ends after
    /// the step it is in. Closing twice does nothing.
    ///
    /// When no other process has the store open, everything is in the single database file afterwards.
    ///
    /// Fails with `CLOSE_IN_CALL` inside an embedder or a reranker that this store has called, and the store stays
    /// open. Neither may wait for a `close()` that was called elsewhere: the two would wait for each other forever.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn close<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let open = self.handle.take();
        promise_from_thread(env, move || open.map_or(Ok(()), Open::close))
    }

    /// Like `close`, but blocks the event loop. Fails with `INVALID_INPUT` while other calls or an `EmbeddingWorker`
    /// are running, because some of them may need the event loop to finish. A function that the store has called is
    /// part of such a call.
    #[napi]
    pub fn close_sync(&self, env: Env) -> napi::Result<()> {
        now(&env, || {
            if !self.handle.is_idle() {
                return Err(invalid(
                    "close",
                    "calls or a worker are still running; await or stop them, or use the form that returns a promise",
                ));
            }
            self.handle.take().map_or(Ok(()), Open::close)
        })
    }

    fn create(
        options: Option<Options>,
        open: impl FnOnce(memoryd::Options) -> memoryd::Result<memoryd::Store>,
    ) -> memoryd::Result<Self> {
        let redacts_in_js = redacts_in_js(options.as_ref());
        let store = open(options.unwrap_or_default().try_into()?)?;
        Ok(Self {
            handle: Handle::new(store),
            redacts_in_js,
        })
    }

    pub(crate) fn handle(&self) -> &Handle {
        &self.handle
    }

    fn call(&self) -> memoryd::Result<Call> {
        self.handle.call()
    }

    fn later<
        T: Send + napi::bindgen_prelude::ToNapiValue + napi::bindgen_prelude::TypeName + 'static,
    >(
        &self,
        work: impl FnOnce(&memoryd::Store) -> memoryd::Result<T> + Send + 'static,
    ) -> Promised<T> {
        let store = self.call();
        promise(move || work(&*store?))
    }

    fn blocking<T>(
        &self,
        env: &Env,
        work: impl FnOnce(&memoryd::Store) -> memoryd::Result<T>,
    ) -> napi::Result<T> {
        now(env, || work(&*self.call()?))
    }

    /// For the calls that redact.
    fn blocking_redaction<T>(
        &self,
        env: &Env,
        work: impl FnOnce(&memoryd::Store) -> memoryd::Result<T>,
    ) -> napi::Result<T> {
        if self.redacts_in_js {
            return now(env, || Err(would_deadlock()));
        }
        self.blocking(env, work)
    }
}

/// Measuring, moving and configuring a store.
#[napi]
impl Store {
    /// Counts and sizes.
    #[napi(ts_return_type = "Promise<Stats>")]
    pub fn stats(&self) -> Promised<Stats> {
        self.later(move |store| Ok(store.stats()?.into()))
    }

    /// Like `stats`, but blocks the event loop.
    #[napi]
    pub fn stats_sync(&self, env: Env) -> napi::Result<Stats> {
        self.blocking(&env, |store| Ok(store.stats()?.into()))
    }

    /// Changes the languages, see `Options.languages`, and builds the text index again if they differ. Fails with
    /// `INVALID_INPUT` when `'auto'` stands beside another one.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn set_languages(
        &self,
        #[napi(ts_arg_type = "Array<Language>")] languages: Vec<String>,
    ) -> Promised<()> {
        self.later(move |store| store.set_languages(&options::languages(languages)?))
    }

    /// Like `setLanguages`, but blocks the event loop.
    #[napi]
    pub fn set_languages_sync(
        &self,
        env: Env,
        #[napi(ts_arg_type = "Array<Language>")] languages: Vec<String>,
    ) -> napi::Result<()> {
        self.blocking(&env, |store| {
            store.set_languages(&options::languages(languages)?)
        })
    }

    /// Builds or removes the index that mode `'typeahead'` needs. It stays part of the file and up to date with every
    /// write. [docs/decisions.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/decisions.md) has what it
    /// adds to the size of a store and to the time to store.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn set_typeahead(&self, on: bool) -> Promised<()> {
        self.later(move |store| store.set_typeahead(on))
    }

    /// Like `setTypeahead`, but blocks the event loop.
    #[napi]
    pub fn set_typeahead_sync(&self, env: Env, on: bool) -> napi::Result<()> {
        self.blocking(&env, |store| store.set_typeahead(on))
    }

    /// Changes the sizes text is split into from now on. What is left out gets its default. Stored passages stay as
    /// they are; storing a document again splits it anew.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn set_passage_sizes(&self, sizes: PassageSizes) -> Promised<()> {
        self.later(move |store| store.set_passage_sizes(&sizes.try_into()?))
    }

    /// Like `setPassageSizes`, but blocks the event loop.
    #[napi]
    pub fn set_passage_sizes_sync(&self, env: Env, sizes: PassageSizes) -> napi::Result<()> {
        self.blocking(&env, |store| store.set_passage_sizes(&sizes.try_into()?))
    }

    /// Writes a copy of the store as it is now to a new file, which `Store.open` opens like any other. Reads and writes
    /// go on meanwhile; what is written after the start is not in the copy.
    ///
    /// The file appears under its name when it is complete. Fails with `IO` if there is a file already.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn backup(&self, path: String) -> Promised<()> {
        self.later(move |store| store.backup(path))
    }

    /// Like `backup`, but blocks the event loop.
    #[napi]
    pub fn backup_sync(&self, env: Env, path: String) -> napi::Result<()> {
        self.blocking(&env, |store| store.backup(path))
    }

    /// Empties the write-ahead log, so that text deleted before is in none of the store's files. Needed only after a
    /// deletion with `purged` false. Waits up to `busyTimeout` for readers and returns false when one was still reading
    /// at the end.
    #[napi(ts_return_type = "Promise<boolean>")]
    pub fn purge(&self) -> Promised<bool> {
        self.later(move |store| store.purge())
    }

    /// Like `purge`, but blocks the event loop.
    #[napi]
    pub fn purge_sync(&self, env: Env) -> napi::Result<bool> {
        self.blocking(&env, |store| store.purge())
    }

    /// Writes everything as JSON Lines to a new file, from one consistent snapshot. `Store.import` reads it back. On
    /// Unix only its owner can read the file. Fails if it exists.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn export(&self, file: String) -> Promised<()> {
        self.later(move |store| export(store, &file))
    }

    /// Like `export`, but blocks the event loop.
    #[napi]
    pub fn export_sync(&self, env: Env, file: String) -> napi::Result<()> {
        self.blocking(&env, |store| export(store, &file))
    }
}

/// Documents and conversations.
#[napi]
impl Store {
    /// Stores a document, replacing the one with the same id.
    ///
    /// Passages that did not change keep their reference, their vector and the observations made from them; the others
    /// are removed with everything derived from them. Storing the same document twice changes nothing.
    ///
    /// The replaced text can stay in the write-ahead log for a while. To be sure that it is gone from the disk, use
    /// `deleteSource` first.
    #[napi(ts_return_type = "Promise<Stored>")]
    pub fn put_document(&self, document: Document) -> Promised<Stored> {
        self.later(move |store| Ok(store.put_document(&document.try_into()?)?.into()))
    }

    /// Like `putDocument`, but blocks the event loop.
    #[napi]
    pub fn put_document_sync(&self, env: Env, document: Document) -> napi::Result<Stored> {
        self.blocking_redaction(&env, |store| {
            Ok(store.put_document(&document.try_into()?)?.into())
        })
    }

    /// Stores several documents like `putDocument`, all or none. Faster than one call for each, because it is one
    /// transaction. Other writers wait until it is done.
    #[napi(ts_return_type = "Promise<Array<Stored>>")]
    pub fn put_documents(&self, documents: Vec<Document>) -> Promised<Vec<Stored>> {
        self.later(move |store| Ok(all(store.put_documents(&try_all(documents)?)?)))
    }

    /// Like `putDocuments`, but blocks the event loop.
    #[napi]
    pub fn put_documents_sync(
        &self,
        env: Env,
        documents: Vec<Document>,
    ) -> napi::Result<Vec<Stored>> {
        self.blocking_redaction(&env, |store| {
            Ok(all(store.put_documents(&try_all(documents)?)?))
        })
    }

    /// Adds turns to the end of a conversation, creating it if needed. A string stands for a conversation with that id.
    ///
    /// A turn with a time that is already stored with the same role, author and text is recognised and not added again,
    /// so a growing log can be passed as a whole each time. A turn with a `key` is recognised by that: when its content
    /// is another one, it is replaced and keeps its reference, and the text, the vector, the hints and the observations
    /// it had are gone. Turns without a time and without a key are always added.
    ///
    /// The author is searched along with the text, but the name alone does not make a turn a hit.
    #[napi(ts_return_type = "Promise<Stored>")]
    pub fn put_turns(
        &self,
        conversation: Either<String, Conversation>,
        turns: Vec<Turn>,
    ) -> Promised<Stored> {
        self.later(move |store| {
            Ok(store
                .put_turns(target(conversation), &try_all(turns)?)?
                .into())
        })
    }

    /// Like `putTurns`, but blocks the event loop.
    #[napi]
    pub fn put_turns_sync(
        &self,
        env: Env,
        conversation: Either<String, Conversation>,
        turns: Vec<Turn>,
    ) -> napi::Result<Stored> {
        self.blocking_redaction(&env, |store| {
            Ok(store
                .put_turns(target(conversation), &try_all(turns)?)?
                .into())
        })
    }

    /// Makes a conversation consist of exactly these turns, creating it if needed. For a log that is kept elsewhere and
    /// was edited, shortened or rewritten there. A string stands for a conversation with that id.
    ///
    /// Compares the turns in their order with the stored ones, by `key` where they have one and else by role, author,
    /// text and time, if one is given. What is the same keeps its reference, its vector, its hints and the observations
    /// made from it. A turn whose key is known gets its new content under the same reference; when the text is another
    /// one, what was derived from the old one goes. Stored turns that are not given are deleted.
    ///
    /// References say in which order turns came. So when a new turn stands before stored ones, those behind it are
    /// stored again under new references. A log that only grows, shrinks or changes in place never comes to that.
    #[napi(ts_return_type = "Promise<Stored>")]
    pub fn replace_turns(
        &self,
        conversation: Either<String, Conversation>,
        turns: Vec<Turn>,
    ) -> Promised<Stored> {
        self.later(move |store| {
            Ok(store
                .replace_turns(target(conversation), &try_all(turns)?)?
                .into())
        })
    }

    /// Like `replaceTurns`, but blocks the event loop.
    #[napi]
    pub fn replace_turns_sync(
        &self,
        env: Env,
        conversation: Either<String, Conversation>,
        turns: Vec<Turn>,
    ) -> napi::Result<Stored> {
        self.blocking_redaction(&env, |store| {
            Ok(store
                .replace_turns(target(conversation), &try_all(turns)?)?
                .into())
        })
    }

    /// Deletes a document or conversation and everything derived from it: text, index entries, vectors, the
    /// observations made from it and the entities that only existed because of them.
    #[napi(ts_return_type = "Promise<Deleted>")]
    pub fn delete_source(&self, id: String) -> Promised<Deleted> {
        self.later(move |store| Ok(store.delete_source(&id)?.into()))
    }

    /// Like `deleteSource`, but blocks the event loop.
    #[napi]
    pub fn delete_source_sync(&self, env: Env, id: String) -> napi::Result<Deleted> {
        self.blocking(&env, |store| Ok(store.delete_source(&id)?.into()))
    }

    /// Deletes a single turn with everything derived from it, as `deleteSource` does for a whole conversation. The
    /// other turns keep their references, and no later turn gets that of the deleted one. A conversation without turns
    /// stays until it is deleted itself.
    #[napi(ts_return_type = "Promise<Deleted>")]
    pub fn delete_turn(&self, reference: String) -> Promised<Deleted> {
        self.later(move |store| Ok(store.delete_turn(&reference.parse()?)?.into()))
    }

    /// Like `deleteTurn`, but blocks the event loop.
    #[napi]
    pub fn delete_turn_sync(&self, env: Env, reference: String) -> napi::Result<Deleted> {
        self.blocking(&env, |store| {
            Ok(store.delete_turn(&reference.parse()?)?.into())
        })
    }

    /// A whole document as it is stored, with `time` set to its last change. Storing it again changes nothing.
    #[napi(ts_return_type = "Promise<Document>")]
    pub fn document(&self, id: String) -> Promised<Document> {
        self.later(move |store| Ok(store.document(&id)?.into()))
    }

    /// Like `document`, but blocks the event loop.
    #[napi]
    pub fn document_sync(&self, env: Env, id: String) -> napi::Result<Document> {
        self.blocking(&env, |store| Ok(store.document(&id)?.into()))
    }

    /// Every turn of a conversation in order.
    #[napi(ts_return_type = "Promise<Array<StoredTurn>>")]
    pub fn turns(&self, conversation: String) -> Promised<Vec<StoredTurn>> {
        self.later(move |store| Ok(all(store.turns(&conversation)?)))
    }

    /// Like `turns`, but blocks the event loop.
    #[napi]
    pub fn turns_sync(&self, env: Env, conversation: String) -> napi::Result<Vec<StoredTurn>> {
        self.blocking(&env, |store| Ok(all(store.turns(&conversation)?)))
    }

    /// The turn that was stored with this `key`. Fails with `NOT_FOUND` when the conversation does not exist or no turn
    /// has the key.
    #[napi(ts_return_type = "Promise<StoredTurn>")]
    pub fn turn(&self, conversation: String, key: String) -> Promised<StoredTurn> {
        self.later(move |store| Ok(store.turn(&conversation, &key)?.into()))
    }

    /// Like `turn`, but blocks the event loop.
    #[napi]
    pub fn turn_sync(
        &self,
        env: Env,
        conversation: String,
        key: String,
    ) -> napi::Result<StoredTurn> {
        self.blocking(&env, |store| Ok(store.turn(&conversation, &key)?.into()))
    }

    /// The document or conversation with this id.
    #[napi(ts_return_type = "Promise<SourceInfo>")]
    pub fn source(&self, id: String) -> Promised<SourceInfo> {
        self.later(move |store| Ok(store.source(&id)?.into()))
    }

    /// Like `source`, but blocks the event loop.
    #[napi]
    pub fn source_sync(&self, env: Env, id: String) -> napi::Result<SourceInfo> {
        self.blocking(&env, |store| Ok(store.source(&id)?.into()))
    }

    /// The collections in use and how many documents and conversations each has, by name.
    #[napi(ts_return_type = "Promise<Array<CollectionInfo>>")]
    pub fn collections(&self, filter: Filter) -> Promised<Vec<CollectionInfo>> {
        self.later(move |store| Ok(all(store.collections(&filter.try_into()?)?)))
    }

    /// Like `collections`, but blocks the event loop.
    #[napi]
    pub fn collections_sync(&self, env: Env, filter: Filter) -> napi::Result<Vec<CollectionInfo>> {
        self.blocking(&env, |store| {
            Ok(all(store.collections(&filter.try_into()?)?))
        })
    }

    /// Documents and conversations that pass the filter, most recently updated first. The time limits apply to
    /// `SourceInfo.updated`.
    #[napi(ts_return_type = "Promise<Array<SourceInfo>>")]
    pub fn sources(&self, filter: Filter, limit: f64) -> Promised<Vec<SourceInfo>> {
        self.later(move |store| {
            Ok(all(
                store.sources(&filter.try_into()?, types::limit(limit)?)?
            ))
        })
    }

    /// Like `sources`, but blocks the event loop.
    #[napi]
    pub fn sources_sync(
        &self,
        env: Env,
        filter: Filter,
        limit: f64,
    ) -> napi::Result<Vec<SourceInfo>> {
        self.blocking(&env, |store| {
            Ok(all(
                store.sources(&filter.try_into()?, types::limit(limit)?)?
            ))
        })
    }
}

/// Hints.
#[napi]
impl Store {
    /// Attaches text that is searched and never returned to passages, turns or sources, all or none. Replaces the hints
    /// a target has. Returns how many were not stored like this already.
    ///
    /// References and passages stay as they are. The hints of a passage or a turn go with its text: when the document
    /// is stored again with another text in this place, when the turn is replaced, or when it is deleted. Those of a
    /// source stay until the source is deleted.
    ///
    /// Fails with `NOT_FOUND` when a target does not exist, and with `INVALID_INPUT` for an entity, which has `aliases`
    /// instead.
    #[napi(ts_return_type = "Promise<number>")]
    pub fn put_hints(&self, hints: Vec<Hint>) -> Promised<f64> {
        self.later(move |store| Ok(store.put_hints(&try_all(hints)?)? as f64))
    }

    /// Like `putHints`, but blocks the event loop.
    #[napi]
    pub fn put_hints_sync(&self, env: Env, hints: Vec<Hint>) -> napi::Result<f64> {
        self.blocking_redaction(&env, |store| Ok(store.put_hints(&try_all(hints)?)? as f64))
    }

    /// Removes the hints of these targets, which are pending again then. Targets without hints are left alone.
    #[napi(ts_return_type = "Promise<Deleted>")]
    pub fn delete_hints(&self, targets: Vec<Origin>) -> Promised<Deleted> {
        self.later(move |store| Ok(store.delete_hints(&try_all(targets)?)?.into()))
    }

    /// Like `deleteHints`, but blocks the event loop.
    #[napi]
    pub fn delete_hints_sync(&self, env: Env, targets: Vec<Origin>) -> napi::Result<Deleted> {
        self.blocking(&env, |store| {
            Ok(store.delete_hints(&try_all(targets)?)?.into())
        })
    }

    /// The hints of a passage, a turn or a source; `null` when it has none.
    #[napi(ts_return_type = "Promise<string | null>")]
    pub fn hint(&self, target: Origin) -> Promised<Option<String>> {
        self.later(move |store| store.hint(&target.try_into()?))
    }

    /// Like `hint`, but blocks the event loop.
    #[napi]
    pub fn hint_sync(&self, env: Env, target: Origin) -> napi::Result<Option<String>> {
        self.blocking(&env, |store| store.hint(&target.try_into()?))
    }

    /// Passages and turns without hints of their own that pass the filter, those of the oldest sources first. For a
    /// caller who writes hints in the background: ask for a few, store something for each, and go on until there are
    /// none.
    #[napi(ts_return_type = "Promise<Array<PendingHint>>")]
    pub fn pending_hints(&self, filter: Filter, limit: f64) -> Promised<Vec<PendingHint>> {
        self.later(move |store| {
            Ok(all(store.pending_hints(
                &filter.try_into()?,
                types::limit(limit)?,
            )?))
        })
    }

    /// Like `pendingHints`, but blocks the event loop.
    #[napi]
    pub fn pending_hints_sync(
        &self,
        env: Env,
        filter: Filter,
        limit: f64,
    ) -> napi::Result<Vec<PendingHint>> {
        self.blocking(&env, |store| {
            Ok(all(store.pending_hints(
                &filter.try_into()?,
                types::limit(limit)?,
            )?))
        })
    }
}

/// Searching and reading.
#[napi]
impl Store {
    /// Searches documents, conversations and the graph together.
    ///
    /// Returns the best hits first, never more text than `Query.budget`, and nothing when nothing is good enough. A
    /// string stands for a query with that text.
    #[napi(ts_return_type = "Promise<Array<Hit>>")]
    pub fn search(&self, query: Either<String, Query>) -> Promised<Vec<Hit>> {
        self.later(move |store| Ok(all(store.search(search::query(query)?)?)))
    }

    /// Like `search`, but blocks the event loop.
    #[napi]
    pub fn search_sync(&self, env: Env, query: Either<String, Query>) -> napi::Result<Vec<Hit>> {
        self.blocking(&env, |store| Ok(all(store.search(search::query(query)?)?)))
    }

    /// Like `search`, with a model that puts the best passages into a new order.
    ///
    /// The reranker gets the text of the query and the first `depth` passages that are good enough to be returned, in
    /// one call, and its scores alone decide their order. Everything behind them stays as it was, and so do entities.
    /// Then the budget is filled. A reranker finds nothing new: raise `depth` to let it look further down, at a cost in
    /// proportion. The same input should give the same scores, or two equal searches can differ. A turn has its author
    /// in front, as in `PendingVector.textToEmbed`.
    ///
    /// What the reranker throws is passed on unchanged. Fails with `MODEL` when it returns something else than one
    /// number for each passage. There is no `Sync` form, because the reranker needs the event loop.
    #[napi(ts_return_type = "Promise<Array<Hit>>")]
    pub fn search_reranked<'env>(
        &self,
        env: &'env Env,
        query: Either<String, Query>,
        #[napi(ts_arg_type = "Reranker")] reranker: Function<RerankArguments, Unknown<'static>>,
        depth: f64,
    ) -> napi::Result<Object<'env>> {
        let store = self.call();
        let reranker = JsReranker::new(&reranker)?;
        promise_from_thread(env, move || {
            let depth = types::whole("depth", depth)?;
            Ok(all::<_, Hit>(store?.search_reranked(
                search::query(query)?,
                &reranker,
                depth,
            )?))
        })
    }

    /// Searches and writes the hits as text for a prompt, see `render`. The budget of the query is that of the text,
    /// everything that is added to the hits included.
    #[napi(ts_return_type = "Promise<Context>")]
    pub fn context(&self, query: Either<String, Query>) -> Promised<Context> {
        self.later(move |store| Ok(store.context(search::query(query)?)?.into()))
    }

    /// Like `context`, but blocks the event loop.
    #[napi]
    pub fn context_sync(&self, env: Env, query: Either<String, Query>) -> napi::Result<Context> {
        self.blocking(&env, |store| {
            Ok(store.context(search::query(query)?)?.into())
        })
    }

    /// Writes hits as text for a prompt.
    ///
    /// The hits stand below the conversation and the day, or the document, they come from, the oldest first. Each turn
    /// has its speaker. Where a turn says something like `last week`, the days it means follow in brackets, counted
    /// from the day it was said; words that can mean different days are left as they are. The stored text is not
    /// changed.
    ///
    /// The hits are taken in their order until the budget is used up, and the last one is cut at a sentence end. So
    /// search with `forContext` before this, or call `context`, which does both.
    #[napi(ts_return_type = "Promise<Context>")]
    pub fn render(
        &self,
        #[napi(ts_arg_type = "Array<Hit>")] hits: Vec<Json>,
        rendering: Option<Rendering>,
    ) -> Promised<Context> {
        self.later(move |store| render(store, hits, rendering))
    }

    /// Like `render`, but blocks the event loop.
    #[napi]
    pub fn render_sync(
        &self,
        env: Env,
        #[napi(ts_arg_type = "Array<Hit>")] hits: Vec<Json>,
        rendering: Option<Rendering>,
    ) -> napi::Result<Context> {
        self.blocking(&env, |store| render(store, hits, rendering))
    }

    /// The item with this reference and its neighbours.
    #[napi(ts_return_type = "Promise<Item>")]
    pub fn open_item(&self, reference: String) -> Promised<Item> {
        self.later(move |store| Ok(store.open_item(&reference.parse()?)?.into()))
    }

    /// Like `openItem`, but blocks the event loop.
    #[napi]
    pub fn open_item_sync(&self, env: Env, reference: String) -> napi::Result<Item> {
        self.blocking(&env, |store| {
            Ok(store.open_item(&reference.parse()?)?.into())
        })
    }
}

/// Vectors.
#[napi]
impl Store {
    /// Stores vectors for passages, replacing the ones they have. The arrays are copied before the call returns.
    ///
    /// The first call decides model and dimension; `clearVectors` allows others again. All vectors are kept in memory
    /// from the first search with a vector on, 4 bytes per dimension and passage.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn put_vectors(&self, model: String, vectors: Vec<PassageVector>) -> Promised<()> {
        self.later(move |store| store.put_vectors(&model, &try_all(vectors)?))
    }

    /// Like `putVectors`, but blocks the event loop.
    #[napi]
    pub fn put_vectors_sync(
        &self,
        env: Env,
        model: String,
        vectors: Vec<PassageVector>,
    ) -> napi::Result<()> {
        self.blocking(&env, |store| store.put_vectors(&model, &try_all(vectors)?))
    }

    /// The model the stored vectors come from; `null` while there are none.
    #[napi(ts_return_type = "Promise<string | null>")]
    pub fn vector_model(&self) -> Promised<Option<String>> {
        self.later(move |store| store.vector_model())
    }

    /// Like `vectorModel`, but blocks the event loop.
    #[napi]
    pub fn vector_model_sync(&self, env: Env) -> napi::Result<Option<String>> {
        self.blocking(&env, |store| store.vector_model())
    }

    /// Records the cosine similarity from which a vector alone is enough in mode `'inject'`, for queries that do not
    /// say it themselves. `null` removes it; then only words and facts are enough there.
    ///
    /// The value belongs to the embedding model: unrelated texts have a similarity of 0.1 with one and 0.7 with
    /// another. Choose it so that questions the store knows nothing about stay below it. It is kept with the vectors,
    /// exported with them, and forgotten with the last one.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn set_min_similarity(
        &self,
        #[napi(ts_arg_type = "number | null")] similarity: Option<f64>,
    ) -> Promised<()> {
        self.later(move |store| store.set_min_similarity(similarity))
    }

    /// Like `setMinSimilarity`, but blocks the event loop.
    #[napi]
    pub fn set_min_similarity_sync(
        &self,
        env: Env,
        #[napi(ts_arg_type = "number | null")] similarity: Option<f64>,
    ) -> napi::Result<()> {
        self.blocking(&env, |store| store.set_min_similarity(similarity))
    }

    /// Gives every passage without a vector one, and returns how many there were.
    ///
    /// The embedder gets the texts of `PendingVector.textToEmbed` in batches. It runs outside of any transaction, so
    /// other reads and writes go on, and what was done before an error stays. A passage that changes while the model
    /// reads it is embedded again. What the embedder throws is passed on unchanged. Fails with `MODEL` when it returns
    /// something else than one `Float32Array` for each text. There is no `Sync` form, because the embedder needs the
    /// event loop.
    #[napi(ts_return_type = "Promise<number>")]
    pub fn embed_pending<'env>(
        &self,
        env: &'env Env,
        #[napi(ts_arg_type = "Embedder")] embedder: Object,
    ) -> napi::Result<Object<'env>> {
        let store = self.call();
        let embedder = JsEmbedder::<false>::new(&embedder)?;
        promise_from_thread(env, move || Ok(store?.embed_pending(&embedder)? as f64))
    }

    /// Passages that have no vector yet, oldest first. A passage is also listed when it has one and what was embedded
    /// has changed since: the author of a turn, or its hints with `Options.embedHints`.
    #[napi(ts_return_type = "Promise<Array<PendingVector>>")]
    pub fn pending_vectors(&self, limit: f64) -> Promised<Vec<PendingVector>> {
        self.later(move |store| Ok(all(store.pending_vectors(types::limit(limit)?)?)))
    }

    /// Like `pendingVectors`, but blocks the event loop.
    #[napi]
    pub fn pending_vectors_sync(&self, env: Env, limit: f64) -> napi::Result<Vec<PendingVector>> {
        self.blocking(&env, |store| {
            Ok(all(store.pending_vectors(types::limit(limit)?)?))
        })
    }

    /// Removes all vectors, for example to change the model. Returns how many there were.
    #[napi(ts_return_type = "Promise<number>")]
    pub fn clear_vectors(&self) -> Promised<f64> {
        self.later(move |store| Ok(store.clear_vectors()? as f64))
    }

    /// Like `clearVectors`, but blocks the event loop.
    #[napi]
    pub fn clear_vectors_sync(&self, env: Env) -> napi::Result<f64> {
        self.blocking(&env, |store| Ok(store.clear_vectors()? as f64))
    }
}

/// The knowledge graph.
#[napi]
impl Store {
    /// Stores an entity, replacing name, kind, aliases and attributes of the one with the same id.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn put_entity(&self, entity: Entity) -> Promised<()> {
        self.later(move |store| store.put_entity(&entity.into()))
    }

    /// Like `putEntity`, but blocks the event loop.
    #[napi]
    pub fn put_entity_sync(&self, env: Env, entity: Entity) -> napi::Result<()> {
        self.blocking_redaction(&env, |store| store.put_entity(&entity.into()))
    }

    /// Stores observations and updates the edges that follow from them. All or none are stored.
    #[napi(ts_return_type = "Promise<Observed>")]
    pub fn observe(&self, observations: Vec<Observation>) -> Promised<Observed> {
        self.later(move |store| Ok(store.observe(&try_all(observations)?)?.into()))
    }

    /// Like `observe`, but blocks the event loop.
    #[napi]
    pub fn observe_sync(&self, env: Env, observations: Vec<Observation>) -> napi::Result<Observed> {
        self.blocking_redaction(&env, |store| {
            Ok(store.observe(&try_all(observations)?)?.into())
        })
    }

    /// Declares what a relation means. Applies to existing observations too. A relation that was never declared is an
    /// event with the default half-life of the library.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn declare_relation(&self, spec: RelationSpec) -> Promised<()> {
        self.later(move |store| store.declare_relation(&spec.try_into()?))
    }

    /// Like `declareRelation`, but blocks the event loop.
    #[napi]
    pub fn declare_relation_sync(&self, env: Env, spec: RelationSpec) -> napi::Result<()> {
        self.blocking(&env, |store| store.declare_relation(&spec.try_into()?))
    }

    /// The declared relations by name.
    #[napi(ts_return_type = "Promise<Array<RelationSpec>>")]
    pub fn relations(&self) -> Promised<Vec<RelationSpec>> {
        self.later(move |store| Ok(all(store.relations()?)))
    }

    /// Like `relations`, but blocks the event loop.
    #[napi]
    pub fn relations_sync(&self, env: Env) -> napi::Result<Vec<RelationSpec>> {
        self.blocking(&env, |store| Ok(all(store.relations()?)))
    }

    /// The entity with this id, or the one it was merged into.
    #[napi(ts_return_type = "Promise<EntityInfo>")]
    pub fn entity(&self, id: String) -> Promised<EntityInfo> {
        self.later(move |store| Ok(store.entity(&id)?.into()))
    }

    /// Like `entity`, but blocks the event loop.
    #[napi]
    pub fn entity_sync(&self, env: Env, id: String) -> napi::Result<EntityInfo> {
        self.blocking(&env, |store| Ok(store.entity(&id)?.into()))
    }

    /// Entities in the order of their ids, starting behind the id `after`; `null` for the first page. For the next page
    /// pass the last id of this one. Merged entities are part of the one they were merged into.
    #[napi(ts_return_type = "Promise<Array<EntityInfo>>")]
    pub fn entities(&self, after: Option<String>, limit: f64) -> Promised<Vec<EntityInfo>> {
        self.later(move |store| Ok(all(store.entities(after.as_deref(), types::limit(limit)?)?)))
    }

    /// Like `entities`, but blocks the event loop.
    #[napi]
    pub fn entities_sync(
        &self,
        env: Env,
        after: Option<String>,
        limit: f64,
    ) -> napi::Result<Vec<EntityInfo>> {
        self.blocking(&env, |store| {
            Ok(all(store.entities(after.as_deref(), types::limit(limit)?)?))
        })
    }

    /// Entities with a name or alias that has a word starting with the query; exact names first.
    #[napi(ts_return_type = "Promise<Array<EntityInfo>>")]
    pub fn find_entities(&self, query: String, limit: f64) -> Promised<Vec<EntityInfo>> {
        self.later(move |store| Ok(all(store.find_entities(&query, types::limit(limit)?)?)))
    }

    /// Like `findEntities`, but blocks the event loop.
    #[napi]
    pub fn find_entities_sync(
        &self,
        env: Env,
        query: String,
        limit: f64,
    ) -> napi::Result<Vec<EntityInfo>> {
        self.blocking(&env, |store| {
            Ok(all(store.find_entities(&query, types::limit(limit)?)?))
        })
    }

    /// Entities named in a text. Compares words without case and accents; no model is involved.
    #[napi(ts_return_type = "Promise<Array<Mention>>")]
    pub fn link(&self, text: String) -> Promised<Vec<Mention>> {
        self.later(move |store| Ok(all(store.link(&text)?)))
    }

    /// Like `link`, but blocks the event loop.
    #[napi]
    pub fn link_sync(&self, env: Env, text: String) -> napi::Result<Vec<Mention>> {
        self.blocking(&env, |store| Ok(all(store.link(&text)?)))
    }

    /// The facts about an entity, as subject or object, that hold at a time. The strongest come first.
    #[napi(ts_return_type = "Promise<Array<Edge>>")]
    pub fn neighbors(&self, entity: String, query: Option<NeighborQuery>) -> Promised<Vec<Edge>> {
        self.later(move |store| neighbors(store, &entity, query))
    }

    /// Like `neighbors`, but blocks the event loop.
    #[napi]
    pub fn neighbors_sync(
        &self,
        env: Env,
        entity: String,
        query: Option<NeighborQuery>,
    ) -> napi::Result<Vec<Edge>> {
        self.blocking(&env, |store| neighbors(store, &entity, query))
    }

    /// Everything a relation of an entity went through, oldest first, with the observations behind it.
    #[napi(ts_return_type = "Promise<Array<HistoryEntry>>")]
    pub fn history(&self, subject: String, relation: String) -> Promised<Vec<HistoryEntry>> {
        self.later(move |store| Ok(all(store.history(&subject, &relation)?)))
    }

    /// Like `history`, but blocks the event loop.
    #[napi]
    pub fn history_sync(
        &self,
        env: Env,
        subject: String,
        relation: String,
    ) -> napi::Result<Vec<HistoryEntry>> {
        self.blocking(&env, |store| Ok(all(store.history(&subject, &relation)?)))
    }

    /// Declares two entities to be the same. `duplicate` lives on in `keep`: its names link to it and its facts count
    /// for it. `unmerge` takes it back.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn merge(&self, keep: String, duplicate: String) -> Promised<()> {
        self.later(move |store| store.merge(&keep, &duplicate))
    }

    /// Like `merge`, but blocks the event loop.
    #[napi]
    pub fn merge_sync(&self, env: Env, keep: String, duplicate: String) -> napi::Result<()> {
        self.blocking(&env, |store| store.merge(&keep, &duplicate))
    }

    /// Makes a merged entity independent again, with the facts that were observed for it.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn unmerge(&self, duplicate: String) -> Promised<()> {
        self.later(move |store| store.unmerge(&duplicate))
    }

    /// Like `unmerge`, but blocks the event loop.
    #[napi]
    pub fn unmerge_sync(&self, env: Env, duplicate: String) -> napi::Result<()> {
        self.blocking(&env, |store| store.unmerge(&duplicate))
    }

    /// Deletes one observation, and with it the entities that only existed because of it. What the others say about the
    /// same fact stays, and a state that this one had ended goes on.
    ///
    /// The observation has to be the stored one in every field, as `history` returns it.
    #[napi(ts_return_type = "Promise<Deleted>")]
    pub fn delete_observation(&self, observation: Observation) -> Promised<Deleted> {
        self.later(move |store| Ok(store.delete_observation(&observation.try_into()?)?.into()))
    }

    /// Like `deleteObservation`, but blocks the event loop.
    #[napi]
    pub fn delete_observation_sync(
        &self,
        env: Env,
        observation: Observation,
    ) -> napi::Result<Deleted> {
        self.blocking_redaction(&env, |store| {
            Ok(store.delete_observation(&observation.try_into()?)?.into())
        })
    }

    /// Deletes an entity, everything merged into it and every observation about them. Text that names it stays; delete
    /// its source to remove that.
    #[napi(ts_return_type = "Promise<Deleted>")]
    pub fn delete_entity(&self, id: String) -> Promised<Deleted> {
        self.later(move |store| Ok(store.delete_entity(&id)?.into()))
    }

    /// Like `deleteEntity`, but blocks the event loop.
    #[napi]
    pub fn delete_entity_sync(&self, env: Env, id: String) -> napi::Result<Deleted> {
        self.blocking(&env, |store| Ok(store.delete_entity(&id)?.into()))
    }
}

/// The limit with which a search finds as many hits as could fit into the budget of the query. `index.js` makes
/// `forContext` of it, because a query is a plain object there.
#[napi(skip_typescript)]
pub fn context_limit(env: Env, query: Query) -> napi::Result<Option<f64>> {
    now(&env, || {
        let query: memoryd::Query = query.try_into()?;
        Ok(query.for_context().limit.map(|limit| limit as f64))
    })
}

fn render(
    store: &memoryd::Store,
    hits: Vec<Json>,
    rendering: Option<Rendering>,
) -> memoryd::Result<Context> {
    let hits = search::hits(hits)?;
    Ok(store.render(hits, &search::rendering(rendering)?)?.into())
}

fn target(conversation: Either<String, Conversation>) -> Target {
    match conversation {
        Either::A(id) => id.into(),
        Either::B(conversation) => conversation.into(),
    }
}

fn neighbors(
    store: &memoryd::Store,
    entity: &str,
    query: Option<NeighborQuery>,
) -> memoryd::Result<Vec<Edge>> {
    let query = query
        .map(TryInto::try_into)
        .transpose()?
        .unwrap_or_default();
    Ok(all(store.neighbors(entity, &query)?))
}

/// Never overwrites a file, which could be the store itself. The new one is as private as the store.
fn export(store: &memoryd::Store, file: &str) -> memoryd::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut writer = BufWriter::new(options.open(file)?);
    store.export(&mut writer)?;
    Ok(writer.flush()?)
}

fn import(path: &str, file: &str, options: memoryd::Options) -> memoryd::Result<memoryd::Store> {
    memoryd::Store::import(path, BufReader::new(File::open(file)?), options)
}

fn redacts_in_js(options: Option<&Options>) -> bool {
    options.is_some_and(|options| matches!(options.redaction, Some(Either::B(_))))
}

fn would_deadlock() -> Error {
    invalid(
        "redaction",
        "a function runs on the event loop, which this call blocks; use the form that returns a promise",
    )
}

fn invalid(field: &'static str, reason: &str) -> Error {
    Error::InvalidInput {
        field: field.into(),
        reason: reason.to_owned(),
    }
}
