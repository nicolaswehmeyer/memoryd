//! In place of the models in a build without them: words alone.

use std::sync::Arc;

use clap::Args;
use memoryd::{Federation, Hit, Options, Query, Store};

#[derive(Args)]
pub struct Models {}

#[derive(Args)]
pub struct ServerSettings {
    #[arg(skip)]
    pub rerank: bool,
}

#[expect(clippy::unused_self, reason = "the same calls as with models")]
impl Models {
    pub fn options(&self) -> Options {
        Options::default()
    }

    pub fn for_server(self, _settings: &ServerSettings) -> Self {
        self
    }

    pub fn follow(&self, _store: &Arc<Store>) {}

    pub fn finish(&self) {}

    pub fn search(&self, store: &Store, query: Query, _rerank: bool) -> memoryd::Result<Vec<Hit>> {
        store.search(query)
    }

    pub fn search_all(
        &self,
        _first: &Store,
        stores: &Federation<'_>,
        query: Query,
        _rerank: bool,
    ) -> memoryd::Result<Vec<Hit>> {
        stores.search(query)
    }

    pub fn keep_up(&self, _store: &Store, _before: Option<&str>) {}
}
