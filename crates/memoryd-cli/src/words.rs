//! In place of the models in a build without them: words alone.

use clap::Args;
use memoryd::{Hit, Query, Store};

#[derive(Args)]
pub struct Models {}

impl Models {
    #[expect(clippy::unused_self, reason = "the same calls as with models")]
    pub fn search(&self, store: &Store, query: Query, _rerank: bool) -> memoryd::Result<Vec<Hit>> {
        store.search(query)
    }

    #[expect(clippy::unused_self, reason = "the same calls as with models")]
    pub fn keep_up(&self, _store: &Store, _before: Option<&str>) {}
}
