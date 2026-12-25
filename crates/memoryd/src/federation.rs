//! One search over several stores.

use serde::{Deserialize, Serialize};

use crate::calls::Call;
use crate::db::Snapshot;
use crate::model::check_key;
use crate::search::{self, Volume};
use crate::{Context, Error, Hit, Query, Rendering, Reranker, Result, Store, context};

/// What a search over several stores may learn from one for the ranking of another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Statistics {
    /// Every store is ranked by its own numbers, as if it were searched alone, and the lists are merged by how well the
    /// best passage of each matches.
    ///
    /// The order of a store's hits among each other, and their evidence, confidence and similarity, do not depend on
    /// the other stores. How many of them are in the result does, and how much of the text of the last one, because the
    /// limit, the budget and [`Query::recent`] count for all stores together. So does
    /// [`Scores::fused`](crate::Scores::fused), which places the hits among those of the others. Whoever must not learn
    /// anything about a store must not get the result of a search that includes it.
    #[default]
    Separate,
    /// How rare a word is and how long a passage is on average are counted over all stores together, as if they were one.
    /// The order is about that of a single store with everything in it. But the order of the hits of one store then
    /// depends on what the others contain: whoever sees them can learn how common a word is there. Only for stores that all
    /// readers of the result may read. They need the same languages.
    Shared,
}

/// Several open stores that are searched as one.
///
/// Each store stays a file of its own and is only read. Every hit says in [`Hit::store`] which one it is from. The limits
/// of a [`Query`] count for the whole result: the budget is spent in the order of the merged list, whichever store a hit
/// is from. The filter and the thresholds apply in every store, with the similarity [each has
/// set](Store::set_min_similarity) for its model. [`Query::per_source`] counts per store, because the same id can stand
/// for two parts of a conversation, and the turns beside a hit are looked for in its own store.
///
/// ```
/// use memoryd::{Federation, Options, Store, Turn};
///
/// # let directory = tempfile::tempdir().unwrap();
/// # let path = |name| directory.path().join(name);
/// let shared = Store::open(path("shared.db"), Options::default())?;
/// let private = Store::open(path("private.db"), Options::default())?;
/// shared.put_turns("standup", &[Turn::new("user", "The harbour fair is on Saturday.")])?;
/// private.put_turns("standup", &[Turn::new("user", "I skip the harbour fair, too loud.")])?;
///
/// let stores = Federation::new().store("shared", &shared).store("private", &private);
/// let hits = stores.search("harbour fair")?;
/// assert_eq!(hits.len(), 2);
/// assert_eq!(hits[0].store.as_deref(), Some("shared"));
/// # Ok::<(), memoryd::Error>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct Federation<'a> {
    stores: Vec<(String, &'a Store)>,
    statistics: Statistics,
}

impl<'a> Federation<'a> {
    /// No store yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a store under the name its hits have. Between equally good hits the store that was added first wins.
    pub fn store(mut self, name: impl Into<String>, store: &'a Store) -> Self {
        self.stores.push((name.into(), store));
        self
    }

    /// Sets what the stores may learn from each other. [`Statistics::Separate`] without it.
    pub fn statistics(mut self, statistics: Statistics) -> Self {
        self.statistics = statistics;
        self
    }

    /// Searches every store and merges the hits into one list, the best first. See [`Store::search`].
    ///
    /// # Errors
    ///
    /// Those of [`Store::search`], from whichever store has one; there is no partial result. [`Error::InvalidInput`] when
    /// two stores have the same name or are the same one, and for [`Statistics::Shared`] between stores with different
    /// languages. [`Error::ModelMismatch`] when the query has a vector and the stores have vectors of different models.
    pub fn search(&self, query: impl Into<Query>) -> Result<Vec<Hit>> {
        self.run(&query.into(), None)
    }

    /// Like [`search`](Self::search), with a model that puts the best passages of all stores into a new order. See
    /// [`Store::search_reranked`].
    ///
    /// # Errors
    ///
    /// Those of [`search`](Self::search) and of [`Store::search_reranked`].
    pub fn search_reranked(
        &self,
        query: impl Into<Query>,
        reranker: &dyn Reranker,
        depth: usize,
    ) -> Result<Vec<Hit>> {
        self.run(&query.into(), Some((reranker, depth)))
    }

    /// Searches and writes the hits as text for a prompt, see [`Store::context`]. What is from different stores stands
    /// below different headings, which name the store.
    ///
    /// # Errors
    ///
    /// Those of [`search`](Self::search).
    pub fn context(&self, query: impl Into<Query>) -> Result<Context> {
        let query = query.into();
        let rendering = Rendering {
            budget: query.budget,
            ..Rendering::default()
        };
        self.render(self.search(query.for_context())?, &rendering)
    }

    /// Writes hits as text for a prompt, see [`Store::render`].
    ///
    /// # Errors
    ///
    /// When a store cannot be read.
    pub fn render(&self, hits: Vec<Hit>, rendering: &Rendering) -> Result<Context> {
        let mut languages = Vec::new();
        for (_, store) in &self.stores {
            for language in store.languages()? {
                if !languages.contains(&language) {
                    languages.push(language);
                }
            }
        }
        Ok(context::render(hits, &languages, rendering))
    }

    fn run(&self, query: &Query, reranker: Option<(&dyn Reranker, usize)>) -> Result<Vec<Hit>> {
        self.check()?;
        // All calls begin before the first store is read, so that none of them is closed in between.
        let mut open: Vec<(Call<'_>, Snapshot<'_>)> = Vec::with_capacity(self.stores.len());
        for (_, store) in &self.stores {
            open.push((store.calls.enter()?, store.database.snapshot()?));
        }
        let volumes: Vec<Volume<'_>> = self
            .stores
            .iter()
            .zip(&open)
            .map(|((name, store), (_, snapshot))| store.volume(Some(name), snapshot))
            .collect();
        search::search(&volumes, self.statistics, query, reranker)
    }

    fn check(&self) -> Result<()> {
        for (index, (name, store)) in self.stores.iter().enumerate() {
            check_key("federation.store", name)?;
            for (other, earlier) in &self.stores[..index] {
                if other == name || std::ptr::eq(*earlier, *store) {
                    return Err(Error::invalid(
                        "federation.store",
                        format!("{name:?} is there twice"),
                    ));
                }
            }
        }
        Ok(())
    }
}
