use memoryd::Statistics;
use napi::Env;
use napi::bindgen_prelude::{
    ClassInstance, Either, Function, JsObjectValue, Object, ToNapiValue, TypeName, Unknown,
};
use napi_derive::napi;

use crate::call::{Promised, now, promise};
use crate::model::{JsReranker, RerankArguments, promise_from_thread};
use crate::open::{Call, Handle};
use crate::store::Store;
use crate::types::search::{self, Context, Hit, Query, Rendering};
use crate::types::{self, all};
use crate::value::Json;

/// Several open stores that are searched as one.
///
/// Each store stays a file of its own and is only read. Every hit says in `Hit.store` which one it is from. The limits
/// of a `Query` count for the whole result: the budget is spent in the order of the merged list, whichever store a hit
/// is from. The filter and the thresholds apply in every store, with the similarity each has set for its model.
/// `Query.perSource` counts per store, because the same id can stand for two parts of a conversation, and the turns
/// beside a hit are looked for in its own store.
///
/// The stores are closed on their own. A call after one of them was closed fails with `CLOSED`.
#[napi]
pub struct Federation {
    stores: Vec<(String, Handle)>,
    statistics: Statistics,
}

/// The use of all stores by one call, from the time it is made.
struct Calls {
    stores: Vec<(String, Call)>,
    statistics: Statistics,
}

impl Calls {
    fn federation(&self) -> memoryd::Federation<'_> {
        let empty = memoryd::Federation::new().statistics(self.statistics);
        self.stores
            .iter()
            .fold(empty, |stores, (name, store)| stores.store(name, store))
    }
}

#[napi]
impl Federation {
    /// Open stores by the names their hits have. Between equally good hits the store that stands first wins; names that
    /// are whole numbers stand before the others, as in every object.
    #[napi(constructor)]
    pub fn new(
        env: Env,
        #[napi(ts_arg_type = "Record<string, Store>")] stores: Object,
        #[napi(ts_arg_type = "Statistics")] statistics: Option<String>,
    ) -> napi::Result<Self> {
        let statistics = now(&env, || {
            statistics.map_or(Ok(Statistics::default()), |name| {
                types::parse("statistics", name)
            })
        })?;
        let stores = Object::keys(&stores)?
            .into_iter()
            .map(|name| {
                let store: ClassInstance<Store> = stores.get_named_property(&name)?;
                Ok((name, store.handle().clone()))
            })
            .collect::<napi::Result<_>>()?;
        Ok(Self { stores, statistics })
    }

    /// Searches every store and merges the hits into one list, the best first. See `Store.search`.
    ///
    /// Fails like `Store.search` when one store does; there is no partial result. Fails with `INVALID_INPUT` when two
    /// names stand for the same store, and for `'shared'` statistics between stores with different languages, and with
    /// `MODEL_MISMATCH` when the query has a vector and the stores have vectors of different models.
    #[napi(ts_return_type = "Promise<Array<Hit>>")]
    pub fn search(&self, query: Either<String, Query>) -> Promised<Vec<Hit>> {
        self.later(move |stores| Ok(all(stores.search(search::query(query)?)?)))
    }

    /// Like `search`, but blocks the event loop.
    #[napi]
    pub fn search_sync(&self, env: Env, query: Either<String, Query>) -> napi::Result<Vec<Hit>> {
        self.blocking(&env, |stores| {
            Ok(all(stores.search(search::query(query)?)?))
        })
    }

    /// Like `search`, with a model that puts the best passages of all stores into a new order. See
    /// `Store.searchReranked`. There is no `Sync` form, because the reranker needs the event loop.
    #[napi(ts_return_type = "Promise<Array<Hit>>")]
    pub fn search_reranked<'env>(
        &self,
        env: &'env Env,
        query: Either<String, Query>,
        #[napi(ts_arg_type = "Reranker")] reranker: Function<RerankArguments, Unknown<'static>>,
        depth: f64,
    ) -> napi::Result<Object<'env>> {
        let calls = self.calls();
        let reranker = JsReranker::new(&reranker)?;
        promise_from_thread(env, move || {
            let depth = types::whole("depth", depth)?;
            let query = search::query(query)?;
            let hits = calls?
                .federation()
                .search_reranked(query, &reranker, depth)?;
            Ok(all::<_, Hit>(hits))
        })
    }

    /// Searches and writes the hits as text for a prompt, see `Store.context`. What is from different stores stands
    /// below different headings, which name the store.
    #[napi(ts_return_type = "Promise<Context>")]
    pub fn context(&self, query: Either<String, Query>) -> Promised<Context> {
        self.later(move |stores| Ok(stores.context(search::query(query)?)?.into()))
    }

    /// Like `context`, but blocks the event loop.
    #[napi]
    pub fn context_sync(&self, env: Env, query: Either<String, Query>) -> napi::Result<Context> {
        self.blocking(&env, |stores| {
            Ok(stores.context(search::query(query)?)?.into())
        })
    }

    /// Writes hits as text for a prompt, see `Store.render`.
    #[napi(ts_return_type = "Promise<Context>")]
    pub fn render(
        &self,
        #[napi(ts_arg_type = "Array<Hit>")] hits: Vec<Json>,
        rendering: Option<Rendering>,
    ) -> Promised<Context> {
        self.later(move |stores| render(stores, hits, rendering))
    }

    /// Like `render`, but blocks the event loop.
    #[napi]
    pub fn render_sync(
        &self,
        env: Env,
        #[napi(ts_arg_type = "Array<Hit>")] hits: Vec<Json>,
        rendering: Option<Rendering>,
    ) -> napi::Result<Context> {
        self.blocking(&env, |stores| render(stores, hits, rendering))
    }

    fn calls(&self) -> memoryd::Result<Calls> {
        let stores = self
            .stores
            .iter()
            .map(|(name, store)| Ok((name.clone(), store.call()?)))
            .collect::<memoryd::Result<_>>()?;
        Ok(Calls {
            stores,
            statistics: self.statistics,
        })
    }

    fn later<T: Send + ToNapiValue + TypeName + 'static>(
        &self,
        work: impl FnOnce(&memoryd::Federation) -> memoryd::Result<T> + Send + 'static,
    ) -> Promised<T> {
        let calls = self.calls();
        promise(move || work(&calls?.federation()))
    }

    fn blocking<T>(
        &self,
        env: &Env,
        work: impl FnOnce(&memoryd::Federation) -> memoryd::Result<T>,
    ) -> napi::Result<T> {
        now(env, || work(&self.calls()?.federation()))
    }
}

fn render(
    stores: &memoryd::Federation,
    hits: Vec<Json>,
    rendering: Option<Rendering>,
) -> memoryd::Result<Context> {
    let hits = search::hits(hits)?;
    Ok(stores.render(hits, &search::rendering(rendering)?)?.into())
}
