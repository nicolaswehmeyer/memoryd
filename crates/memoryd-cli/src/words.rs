//! In place of the models in a build without them: words alone.

use clap::Args;
use memoryd::{Federation, Hit, Query, Store};

#[derive(Args)]
pub struct Models {}

impl Models {
    #[expect(clippy::unused_self, reason = "the same calls as with models")]
    pub fn search(&self, store: &Store, query: Query, _rerank: bool) -> memoryd::Result<Vec<Hit>> {
        store.search(query)
    }

    #[expect(clippy::unused_self, reason = "the same calls as with models")]
    pub fn search_all(
        &self,
        _first: &Store,
        stores: &Federation<'_>,
        query: Query,
        _rerank: bool,
    ) -> memoryd::Result<Vec<Hit>> {
        stores.search(query)
    }

    #[expect(clippy::unused_self, reason = "the same calls as with models")]
    pub fn keep_up(&self, _store: &Store, _before: Option<&str>) {}
}
