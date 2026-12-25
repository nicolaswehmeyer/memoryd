use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;

use memoryd::{
    Conversation, Document, Entity, Filter, Hint, Hit, Language, NeighborQuery, Observation,
    Options, Origin, PassageSizes, PassageVector, Query, Reference, RelationSpec, Rendering, Turn,
};
use pyo3::prelude::*;

use crate::error::exception;
use crate::file::PyFile;
use crate::input::FromPython;
use crate::model::{PyEmbedder, PyReranker};
use crate::output::ToPython;

/// An argument converted by [`FromPython`].
pub struct Arg<T>(pub T);

impl<'py, T: FromPython> FromPyObject<'_, 'py> for Arg<T> {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        T::from_python(&value, "argument").map(Self)
    }
}

/// Runs a call of the library while other Python threads continue.
pub fn detached<T: Send>(
    py: Python<'_>,
    call: impl FnOnce() -> memoryd::Result<T> + Send,
) -> PyResult<T> {
    py.detach(call).map_err(|error| exception(py, error))
}

/// A memory in one file.
///
/// Can be shared between threads: reads run side by side and see the last completed write, writes wait for each
/// other, and other Python threads run meanwhile. Several processes may open the same file, as long as they run
/// on the same machine. Every write is one transaction; when it fails, nothing of it is stored.
///
/// While a store is open, its last writes are in a second file next to it with the suffix ``-wal``.
/// :meth:`backup` makes a complete copy at any time; after the last :meth:`close` the store is a single file
/// that can be copied and moved.
///
/// Within one process, use the file of an open store only through this package. Another SQLite, such as the
/// module ``sqlite3``, or code that reads the file itself, cancels the file locks when it closes the file and
/// can corrupt it. Other processes may read the file with any SQLite.
///
/// :meth:`open` and :meth:`import_` create one. Use it as a context manager or call :meth:`close`.
#[pyclass(frozen, module = "memoryd")]
pub struct Store(pub Arc<memoryd::Store>);

impl Store {
    fn call<'py, T: ToPython + Send>(
        &self,
        py: Python<'py>,
        call: impl FnOnce(&memoryd::Store) -> memoryd::Result<T> + Send,
    ) -> PyResult<Bound<'py, PyAny>> {
        detached(py, || call(&self.0))?.to_python(py)
    }
}

pub type Returned<'py> = PyResult<Bound<'py, PyAny>>;

#[pymethods]
impl Store {
    /// Opens the store at ``path``, creating it if there is no file and upgrading it if it is from an older
    /// version.
    ///
    /// Raises :class:`NewerSchemaError` for a file from a newer version and :class:`NotAStoreError` for any other
    /// file; neither is changed. A version that is older than an upgraded file refuses it from then on.
    #[staticmethod]
    #[pyo3(signature = (path, options = None))]
    fn open(py: Python<'_>, path: PathBuf, options: Option<Arg<Options>>) -> PyResult<Self> {
        let options = options.map(|options| options.0).unwrap_or_default();
        detached(py, || memoryd::Store::open(path, options)).map(|store| Self(Arc::new(store)))
    }

    /// Creates a store at ``path`` from an export, read from a binary file object.
    ///
    /// References, times, languages and vectors stay the same. Raises :class:`NotEmptyError` if there is something
    /// in the store already, and :class:`ImportFailedError` if the export is damaged or incomplete. Nothing is
    /// imported then. The redaction of ``options`` applies.
    #[staticmethod]
    #[pyo3(signature = (path, file, options = None))]
    fn import_(
        py: Python<'_>,
        path: PathBuf,
        file: Py<PyAny>,
        options: Option<Arg<Options>>,
    ) -> PyResult<Self> {
        let options = options.map(|options| options.0).unwrap_or_default();
        let reader = BufReader::new(PyFile(file));
        detached(py, || memoryd::Store::import(path, reader, options))
            .map(|store| Self(Arc::new(store)))
    }

    /// Writes everything as JSON Lines to a binary file object, from one consistent snapshot.
    ///
    /// :meth:`import_` reads it back.
    fn export<'py>(&self, py: Python<'py>, file: Py<PyAny>) -> Returned<'py> {
        self.call(py, |store| {
            let mut writer = BufWriter::new(PyFile(file));
            store.export(&mut writer)?;
            Ok(writer.flush()?)
        })
    }

    /// Closes the store and reports what goes wrong. Leaving a ``with`` block does the same.
    ///
    /// Waits for calls that are still running in other threads, each of which ends with its real result; any other
    /// call raises :class:`ClosedError` from now on. Closing twice does nothing. When no other process has the
    /// store open, everything is in the single database file afterwards.
    ///
    /// Raises :class:`CloseInCallError` when a function that the store has called closes it: a redaction function,
    /// a model or a file object. The store stays open. Such a function must not wait for another thread that closes
    /// the store either: the two would wait for each other forever.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        // Without the lock of the interpreter, which the calls it waits for may need for a hook.
        detached(py, || self.0.close())
    }

    fn __enter__(this: Py<Self>) -> Py<Self> {
        this
    }

    #[pyo3(signature = (*_exception))]
    fn __exit__(
        &self,
        py: Python<'_>,
        _exception: &Bound<'_, pyo3::types::PyTuple>,
    ) -> PyResult<()> {
        self.close(py)
    }

    /// Counts and sizes.
    fn stats<'py>(&self, py: Python<'py>) -> Returned<'py> {
        self.call(py, memoryd::Store::stats)
    }

    /// Changes the languages, see :attr:`Options.languages`.
    ///
    /// Builds the text index again if they differ. Raises :class:`InvalidInputError` when ``"auto"`` stands beside another one.
    fn set_languages<'py>(&self, py: Python<'py>, languages: &Bound<'py, PyAny>) -> Returned<'py> {
        let languages = Vec::<Language>::from_python(languages, "languages")?;
        self.call(py, |store| store.set_languages(&languages))
    }

    /// Builds or removes the index that the mode ``"typeahead"`` needs.
    ///
    /// It stays part of the file and up to date with every write. ``docs/decisions.md`` in the repository has what it
    /// adds to the size of a store and to the time to store.
    fn set_typeahead<'py>(&self, py: Python<'py>, on: bool) -> Returned<'py> {
        self.call(py, |store| store.set_typeahead(on))
    }

    /// Empties the write-ahead log, so that text deleted before is in none of the store's files.
    ///
    /// Needed only after a deletion with ``purged`` false. Waits up to ``Options.busy_timeout`` for readers and
    /// returns false when one was still reading at the end.
    fn purge<'py>(&self, py: Python<'py>) -> Returned<'py> {
        self.call(py, |store| store.purge())
    }

    /// Writes a copy of the store as it is now to a new file, which :meth:`open` opens like any other.
    ///
    /// Reads and writes go on meanwhile; what is written after the start is not in the copy. The file appears under
    /// its name when it is complete. Raises :class:`TransferError` if there is a file already.
    fn backup<'py>(&self, py: Python<'py>, path: PathBuf) -> Returned<'py> {
        self.call(py, |store| store.backup(path))
    }

    /// Changes the sizes text is split into from now on.
    ///
    /// Stored passages stay as they are; storing a document again splits it anew.
    fn set_passage_sizes<'py>(&self, py: Python<'py>, sizes: Arg<PassageSizes>) -> Returned<'py> {
        self.call(py, |store| store.set_passage_sizes(&sizes.0))
    }

    /// Stores a document, replacing the one with the same id.
    ///
    /// Passages that did not change keep their reference, their vector and the observations made from them; the
    /// others are removed with everything derived from them. Storing the same document twice changes nothing.
    ///
    /// The replaced text can stay in the write-ahead log for a while. To be sure that it is gone from the disk, use
    /// :meth:`delete_source` first.
    fn put_document<'py>(&self, py: Python<'py>, document: Arg<Document>) -> Returned<'py> {
        self.call(py, |store| store.put_document(&document.0))
    }

    /// Stores several documents like :meth:`put_document`, all or none.
    ///
    /// Faster than one call for each, because it is one transaction. Other writers wait until it is done.
    fn put_documents<'py>(&self, py: Python<'py>, documents: Arg<Vec<Document>>) -> Returned<'py> {
        self.call(py, |store| store.put_documents(&documents.0))
    }

    /// Adds turns to the end of a conversation, creating it if needed.
    ///
    /// A string stands for a conversation with that id. A turn with a time that is already stored with the same
    /// role, author and text is recognised and not added again, so a growing log can be passed as a whole each
    /// time. A turn with a :attr:`Turn.key` is recognised by that: when its content is another one, it is replaced and
    /// keeps its reference, and the text, the vector, the hints and the observations it had are gone. Turns without a
    /// time and without a key are always added.
    ///
    /// The author is searched along with the text, but the name alone does not make a turn a hit.
    fn put_turns<'py>(
        &self,
        py: Python<'py>,
        conversation: Arg<Conversation>,
        turns: Arg<Vec<Turn>>,
    ) -> Returned<'py> {
        self.call(py, |store| store.put_turns(conversation.0, &turns.0))
    }

    /// Makes a conversation consist of exactly these turns, creating it if needed.
    ///
    /// For a log that is kept elsewhere and was edited, shortened or rewritten there. Compares the turns in their
    /// order with the stored ones, by :attr:`Turn.key` where they have one and else by role, author, text and time, if
    /// one is given. What is the same keeps its reference, its vector, its hints and the observations made from it. A
    /// turn whose key is known gets its new content under the same reference; when the text is another one, what was
    /// derived from the old one goes. Stored turns that are not given are deleted.
    ///
    /// References say in which order turns came. So when a new turn stands before stored ones, those behind it are
    /// stored again under new references. A log that only grows, shrinks or changes in place never comes to that.
    fn replace_turns<'py>(
        &self,
        py: Python<'py>,
        conversation: Arg<Conversation>,
        turns: Arg<Vec<Turn>>,
    ) -> Returned<'py> {
        self.call(py, |store| store.replace_turns(conversation.0, &turns.0))
    }

    /// Deletes a document or conversation and everything derived from it.
    ///
    /// That is text, index entries, vectors, the observations made from it and the entities that only existed
    /// because of them.
    fn delete_source<'py>(&self, py: Python<'py>, id: &str) -> Returned<'py> {
        self.call(py, |store| store.delete_source(id))
    }

    /// Deletes a single turn with everything derived from it, as :meth:`delete_source` does for a whole
    /// conversation.
    ///
    /// The other turns keep their references, and no later turn gets that of the deleted one. A conversation
    /// without turns stays until it is deleted itself.
    fn delete_turn<'py>(&self, py: Python<'py>, reference: Arg<Reference>) -> Returned<'py> {
        self.call(py, |store| store.delete_turn(&reference.0))
    }

    /// Every turn of a conversation in order.
    fn turns<'py>(&self, py: Python<'py>, conversation: &str) -> Returned<'py> {
        self.call(py, |store| store.turns(conversation))
    }

    /// The turn that was stored with this :attr:`Turn.key`.
    fn turn<'py>(&self, py: Python<'py>, conversation: &str, key: &str) -> Returned<'py> {
        self.call(py, |store| store.turn(conversation, key))
    }

    /// A whole document as it is stored, with ``time`` set to its last change.
    ///
    /// Storing it again changes nothing.
    fn document<'py>(&self, py: Python<'py>, id: &str) -> Returned<'py> {
        self.call(py, |store| store.document(id))
    }

    /// The document or conversation with this id.
    fn source<'py>(&self, py: Python<'py>, id: &str) -> Returned<'py> {
        self.call(py, |store| store.source(id))
    }

    /// The collections in use and how many documents and conversations each has, by name.
    fn collections<'py>(&self, py: Python<'py>, filter: Arg<Filter>) -> Returned<'py> {
        self.call(py, |store| store.collections(&filter.0))
    }

    /// Documents and conversations that pass the filter, most recently updated first.
    ///
    /// The time limits apply to :attr:`SourceInfo.updated`.
    fn sources<'py>(
        &self,
        py: Python<'py>,
        filter: Arg<Filter>,
        limit: &Bound<'py, PyAny>,
    ) -> Returned<'py> {
        let limit = usize::from_python(limit, "limit")?;
        self.call(py, |store| store.sources(&filter.0, limit))
    }

    /// Searches documents, conversations and the graph together.
    ///
    /// Returns the best hits first, never more text than :attr:`Query.budget`, and nothing when nothing is good
    /// enough. A string stands for a query with that text.
    fn search<'py>(&self, py: Python<'py>, query: Arg<Query>) -> Returned<'py> {
        self.call(py, |store| store.search(query.0))
    }

    /// Like :meth:`search`, with a model that puts the best passages into a new order.
    ///
    /// The reranker gets the text of the query and the first ``depth`` passages that are good enough to be
    /// returned, in one call, and its scores alone decide their order. Everything behind them stays as it was, and
    /// so do entities. Then the budget is filled. A reranker finds nothing new: raise ``depth`` to let it look
    /// further down, at a cost in proportion. The same input should give the same scores, or two equal searches can
    /// differ. A turn has its author in front, as in :attr:`PendingVector.text_to_embed`.
    ///
    /// What the reranker raises is passed on unchanged. Raises :class:`ModelError` when it returns another number
    /// of scores than it got passages, or one that is not a number. It runs while the search is reading, so a
    /// deletion meanwhile reports ``purged`` false.
    fn search_reranked<'py>(
        &self,
        py: Python<'py>,
        query: Arg<Query>,
        reranker: Py<PyAny>,
        depth: &Bound<'py, PyAny>,
    ) -> Returned<'py> {
        let depth = usize::from_python(depth, "depth")?;
        let reranker = PyReranker(reranker);
        self.call(py, |store| store.search_reranked(query.0, &reranker, depth))
    }

    /// Searches and writes the hits as text for a prompt, see :meth:`render`.
    ///
    /// The budget of the query is that of the text, everything that is added to the hits included.
    fn context<'py>(&self, py: Python<'py>, query: Arg<Query>) -> Returned<'py> {
        self.call(py, |store| store.context(query.0))
    }

    /// Writes hits as text for a prompt.
    ///
    /// The hits stand below the conversation and the day, or the document, they come from, the oldest first. Each
    /// turn has its speaker. Where a turn says something like ``last week``, the days it means follow in brackets,
    /// counted from the day it was said; words that can mean different days are left as they are. The stored text
    /// is not changed.
    ///
    /// The hits are taken in their order until the budget is used up, and the last one is cut at a sentence end. So
    /// search with :meth:`Query.for_context` before this, or call :meth:`context`, which does both.
    #[pyo3(signature = (hits, rendering = None))]
    fn render<'py>(
        &self,
        py: Python<'py>,
        hits: Arg<Vec<Hit>>,
        rendering: Option<Arg<Rendering>>,
    ) -> Returned<'py> {
        let rendering = rendering.map(|rendering| rendering.0).unwrap_or_default();
        self.call(py, |store| store.render(hits.0, &rendering))
    }

    /// The item with this reference and its neighbours.
    fn open_item<'py>(&self, py: Python<'py>, reference: Arg<Reference>) -> Returned<'py> {
        self.call(py, |store| store.open_item(&reference.0))
    }

    /// Attaches text that is searched and never returned to passages, turns or sources, all or none.
    ///
    /// Replaces the hints a target has. Returns how many were not stored like this already.
    ///
    /// References and passages stay as they are. The hints of a passage or a turn go with its text: when the document
    /// is stored again with another text in this place, when the turn is replaced, or when it is deleted. Those of a
    /// source stay until the source is deleted. An entity has :attr:`Entity.aliases` instead.
    fn put_hints<'py>(&self, py: Python<'py>, hints: Arg<Vec<Hint>>) -> Returned<'py> {
        self.call(py, |store| store.put_hints(&hints.0))
    }

    /// Removes the hints of these targets, which are pending again then. Targets without hints are left alone.
    fn delete_hints<'py>(&self, py: Python<'py>, targets: Arg<Vec<Origin>>) -> Returned<'py> {
        self.call(py, |store| store.delete_hints(&targets.0))
    }

    /// The hints of a passage, a turn or a source; ``None`` when it has none.
    fn hint<'py>(&self, py: Python<'py>, target: Arg<Origin>) -> Returned<'py> {
        self.call(py, |store| store.hint(&target.0))
    }

    /// Passages and turns without hints of their own that pass the filter, those of the oldest sources first.
    ///
    /// For a caller who writes hints in the background: ask for a few, store something for each, and go on until there
    /// are none.
    fn pending_hints<'py>(
        &self,
        py: Python<'py>,
        filter: Arg<Filter>,
        limit: &Bound<'py, PyAny>,
    ) -> Returned<'py> {
        let limit = usize::from_python(limit, "limit")?;
        self.call(py, |store| store.pending_hints(&filter.0, limit))
    }

    /// Stores vectors for passages, replacing the ones they have.
    ///
    /// The first call decides model and dimension; :meth:`clear_vectors` allows others again. All vectors are kept
    /// in memory from the first search with a vector on, 4 bytes per dimension and passage.
    ///
    /// Embed :attr:`PendingVector.text_to_embed`, which has the author of a turn in front of what they said;
    /// :meth:`embed_pending` does all of this. In mode ``"ask"`` the nearest passages are then found without a word
    /// in common. A strict search finds nothing by its vector alone until somebody says how similar is similar
    /// enough, see :meth:`set_min_similarity`.
    fn put_vectors<'py>(
        &self,
        py: Python<'py>,
        model: &str,
        vectors: Arg<Vec<PassageVector>>,
    ) -> Returned<'py> {
        self.call(py, |store| store.put_vectors(model, &vectors.0))
    }

    /// Passages that have no vector yet, oldest first.
    ///
    /// A passage is also listed when it has one and what was embedded has changed since: the author of a turn, or its
    /// hints with :attr:`Options.embed_hints`.
    fn pending_vectors<'py>(&self, py: Python<'py>, limit: &Bound<'py, PyAny>) -> Returned<'py> {
        let limit = usize::from_python(limit, "limit")?;
        self.call(py, |store| store.pending_vectors(limit))
    }

    /// Gives every passage without a vector one, and returns how many there were.
    ///
    /// The embedder gets the texts of :attr:`PendingVector.text_to_embed` in batches. It runs outside of any
    /// transaction, so other reads and writes go on, and what was done before an error stays. A passage that changes
    /// while the embedder reads it is embedded again. What the embedder raises is passed on unchanged. Raises
    /// :class:`ModelError` when it returns another number of vectors than it got texts.
    ///
    /// An :class:`EmbeddingWorker` does this in the background.
    fn embed_pending<'py>(&self, py: Python<'py>, embedder: Arg<PyEmbedder>) -> Returned<'py> {
        self.call(py, |store| store.embed_pending(&embedder.0))
    }

    /// The model the stored vectors come from; ``None`` while there are none.
    fn vector_model<'py>(&self, py: Python<'py>) -> Returned<'py> {
        self.call(py, |store| store.vector_model())
    }

    /// Records the cosine similarity from which a vector alone is enough in mode ``"inject"``.
    ///
    /// It applies to queries that do not say it themselves. ``None`` removes it; then only words and facts are
    /// enough there. The value belongs to the embedding model: unrelated texts have a similarity of 0.1 with one
    /// and 0.7 with another. Choose it so that questions the store knows nothing about stay below it. It is kept
    /// with the vectors, exported with them, and forgotten with the last one.
    fn set_min_similarity<'py>(&self, py: Python<'py>, similarity: Option<f64>) -> Returned<'py> {
        self.call(py, |store| store.set_min_similarity(similarity))
    }

    /// Removes all vectors, for example to change the model. Returns how many there were.
    fn clear_vectors<'py>(&self, py: Python<'py>) -> Returned<'py> {
        self.call(py, memoryd::Store::clear_vectors)
    }

    /// Stores an entity, replacing name, kind, aliases and attributes of the one with the same id.
    fn put_entity<'py>(&self, py: Python<'py>, entity: Arg<Entity>) -> Returned<'py> {
        self.call(py, |store| store.put_entity(&entity.0))
    }

    /// Stores observations and updates the edges that follow from them. All or none are stored.
    fn observe<'py>(&self, py: Python<'py>, observations: Arg<Vec<Observation>>) -> Returned<'py> {
        self.call(py, |store| store.observe(&observations.0))
    }

    /// Declares what a relation means. Applies to existing observations too.
    ///
    /// A relation that was never declared is an event with the default half-life of the library.
    fn declare_relation<'py>(&self, py: Python<'py>, spec: Arg<RelationSpec>) -> Returned<'py> {
        self.call(py, |store| store.declare_relation(&spec.0))
    }

    /// The declared relations by name.
    fn relations<'py>(&self, py: Python<'py>) -> Returned<'py> {
        self.call(py, memoryd::Store::relations)
    }

    /// The entity with this id, or the one it was merged into.
    fn entity<'py>(&self, py: Python<'py>, id: &str) -> Returned<'py> {
        self.call(py, |store| store.entity(id))
    }

    /// Entities in the order of their ids, starting behind the id ``after``.
    ///
    /// Pass ``None`` for the first page and the last id of a page for the next one. Merged entities are part of the
    /// one they were merged into.
    fn entities<'py>(
        &self,
        py: Python<'py>,
        after: Option<&str>,
        limit: &Bound<'py, PyAny>,
    ) -> Returned<'py> {
        let limit = usize::from_python(limit, "limit")?;
        self.call(py, |store| store.entities(after, limit))
    }

    /// Entities with a name or alias that has a word starting with the query; exact names first.
    fn find_entities<'py>(
        &self,
        py: Python<'py>,
        query: &str,
        limit: &Bound<'py, PyAny>,
    ) -> Returned<'py> {
        let limit = usize::from_python(limit, "limit")?;
        self.call(py, |store| store.find_entities(query, limit))
    }

    /// Entities named in a text. Compares words without case and accents; no model is involved.
    fn link<'py>(&self, py: Python<'py>, text: &str) -> Returned<'py> {
        self.call(py, |store| store.link(text))
    }

    /// The facts about an entity, as subject or object, that hold at a time. The strongest come first.
    #[pyo3(signature = (entity, query = None))]
    fn neighbors<'py>(
        &self,
        py: Python<'py>,
        entity: &str,
        query: Option<Arg<NeighborQuery>>,
    ) -> Returned<'py> {
        let query = query.map(|query| query.0).unwrap_or_default();
        self.call(py, |store| store.neighbors(entity, &query))
    }

    /// Everything a relation of an entity went through, oldest first, with the observations behind it.
    fn history<'py>(&self, py: Python<'py>, subject: &str, relation: &str) -> Returned<'py> {
        self.call(py, |store| store.history(subject, relation))
    }

    /// Declares two entities to be the same.
    ///
    /// ``duplicate`` lives on in ``keep``: its names link to it and its facts count for it. :meth:`unmerge` takes
    /// it back.
    fn merge<'py>(&self, py: Python<'py>, keep: &str, duplicate: &str) -> Returned<'py> {
        self.call(py, |store| store.merge(keep, duplicate))
    }

    /// Makes a merged entity independent again, with the facts that were observed for it.
    fn unmerge<'py>(&self, py: Python<'py>, duplicate: &str) -> Returned<'py> {
        self.call(py, |store| store.unmerge(duplicate))
    }

    /// Deletes one observation, and with it the entities that only existed because of it.
    ///
    /// What the others say about the same fact stays, and a state that this one had ended goes on. The observation
    /// has to be the stored one in every field, as :meth:`history` returns it.
    fn delete_observation<'py>(
        &self,
        py: Python<'py>,
        observation: Arg<Observation>,
    ) -> Returned<'py> {
        self.call(py, |store| store.delete_observation(&observation.0))
    }

    /// Deletes an entity, everything merged into it and every observation about them.
    ///
    /// Text that names it stays; delete its source to remove that.
    fn delete_entity<'py>(&self, py: Python<'py>, id: &str) -> Returned<'py> {
        self.call(py, |store| store.delete_entity(id))
    }
}
