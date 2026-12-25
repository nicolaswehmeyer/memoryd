use std::sync::Arc;

use memoryd::{Hit, Query, Rendering, Statistics};
use pyo3::prelude::*;
use pyo3::types::PyMapping;

use crate::input::FromPython;
use crate::model::PyReranker;
use crate::output::ToPython;
use crate::store::{Arg, Returned, Store, detached};

/// Several open stores that are searched as one.
///
/// ``stores`` has them by the name their hits have in :attr:`Hit.store`. Between equally good hits the store that comes
/// first wins. ``statistics`` says what the stores may learn from each other, see :data:`Statistics`.
///
/// Each store stays a file of its own and is only read; the caller closes it. The limits of a :class:`Query` count for
/// the whole result: the budget is spent in the order of the merged list, whichever store a hit is from. The filter and
/// the thresholds apply in every store, with the similarity each has set for its model, see
/// :meth:`Store.set_min_similarity`. :attr:`Query.per_source` counts per store, because the same id can stand for two
/// parts of a conversation, and the turns beside a hit are looked for in its own store.
///
/// Can be shared between threads. A search raises :class:`ClosedError` when one of the stores is closed; a store that is
/// closed during a search waits for its end.
#[pyclass(frozen, module = "memoryd")]
pub struct Federation {
    stores: Vec<(String, Arc<memoryd::Store>)>,
    statistics: Statistics,
}

impl Federation {
    fn call<'py, T: ToPython + Send>(
        &self,
        py: Python<'py>,
        call: impl FnOnce(memoryd::Federation<'_>) -> memoryd::Result<T> + Send,
    ) -> Returned<'py> {
        let stores = memoryd::Federation::new().statistics(self.statistics);
        let stores = self
            .stores
            .iter()
            .fold(stores, |stores, (name, store)| stores.store(name, store));
        detached(py, || call(stores))?.to_python(py)
    }
}

#[pymethods]
impl Federation {
    #[new]
    #[pyo3(signature = (stores, *, statistics = None))]
    fn new(stores: &Bound<'_, PyMapping>, statistics: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let statistics = statistics
            .map(|statistics| Statistics::from_python(statistics, "statistics"))
            .transpose()?;
        let stores = stores.items()?.into_iter().map(|item| {
            let (name, store): (String, Bound<'_, Store>) = item.extract()?;
            Ok((name, Arc::clone(&store.get().0)))
        });
        Ok(Self {
            stores: stores.collect::<PyResult<_>>()?,
            statistics: statistics.unwrap_or_default(),
        })
    }

    /// Searches every store and merges the hits into one list, the best first. See :meth:`Store.search`.
    ///
    /// Raises what :meth:`Store.search` raises, from whichever store has it; there is no partial result. Raises
    /// :class:`InvalidInputError` when a store is there twice, and for the statistics ``"shared"`` between stores with
    /// different languages, and :class:`ModelMismatchError` when the query has a vector and the stores have vectors of
    /// different models.
    fn search<'py>(&self, py: Python<'py>, query: Arg<Query>) -> Returned<'py> {
        self.call(py, |stores| stores.search(query.0))
    }

    /// Like :meth:`search`, with a model that puts the best passages of all stores into a new order. See
    /// :meth:`Store.search_reranked`.
    fn search_reranked<'py>(
        &self,
        py: Python<'py>,
        query: Arg<Query>,
        reranker: Py<PyAny>,
        depth: &Bound<'py, PyAny>,
    ) -> Returned<'py> {
        let depth = usize::from_python(depth, "depth")?;
        let reranker = PyReranker(reranker);
        self.call(py, |stores| {
            stores.search_reranked(query.0, &reranker, depth)
        })
    }

    /// Searches and writes the hits as text for a prompt, see :meth:`Store.context`.
    ///
    /// What is from different stores stands below different headings, which name the store.
    fn context<'py>(&self, py: Python<'py>, query: Arg<Query>) -> Returned<'py> {
        self.call(py, |stores| stores.context(query.0))
    }

    /// Writes hits as text for a prompt, see :meth:`Store.render`.
    #[pyo3(signature = (hits, rendering = None))]
    fn render<'py>(
        &self,
        py: Python<'py>,
        hits: Arg<Vec<Hit>>,
        rendering: Option<Arg<Rendering>>,
    ) -> Returned<'py> {
        let rendering = rendering.map(|rendering| rendering.0).unwrap_or_default();
        self.call(py, |stores| stores.render(hits.0, &rendering))
    }
}
