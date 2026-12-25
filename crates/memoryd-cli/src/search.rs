use std::path::PathBuf;

use clap::Args;
use memoryd::{
    Federation, Filter, ItemKind, Mode, Query, Reference, Rendering, SourceKind, Statistics,
    Timestamp,
};

use crate::failure::Failure;
use crate::input;
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// Search documents, conversations and the graph
///
/// Prints the best hits first, and nothing when nothing is good enough.
#[derive(Args)]
pub struct Search {
    /// A question or keywords
    query: String,
    /// The same question in other words or another language; can be repeated, up to 7 times. The best match with any counts
    #[arg(long = "phrasing", value_name = "TEXT")]
    phrasings: Vec<String>,
    /// ask: a good part of what the query says is enough; inject: a hit must contain most of it, for context nobody
    /// asked for; typeahead: every word is the start of one, see `memoryd typeahead`
    #[arg(long, default_value = "ask", value_parser = input::one_of::<Mode>(&["ask", "inject", "typeahead"]), hide_possible_values = true)]
    mode: Mode,
    /// Most characters of text to return, all hits together
    #[arg(long, value_name = "CHARS", default_value_t = Query::DEFAULT_BUDGET)]
    budget: usize,
    /// Cut no hit, however long they are together; without --limit the first ten
    #[arg(long, conflicts_with = "budget")]
    no_budget: bool,
    /// Most hits to return; without it as many as fit into the budget
    #[arg(long, value_name = "N")]
    limit: Option<usize>,
    /// Most passages of the same source
    #[arg(long, value_name = "N", default_value_t = Query::DEFAULT_PER_SOURCE)]
    per_source: usize,
    /// How much of the query a hit must contain, from 0 to 1; replaces the threshold of the mode
    #[arg(long, value_name = "SHARE")]
    min_evidence: Option<f64>,
    /// How sure a hit must be, from 0 to 0.5. 0.01 leaves out what is hardly about the question; higher values also lose
    /// answers
    #[arg(long, value_name = "CONFIDENCE")]
    min_confidence: Option<f64>,
    /// Only this kind; can be repeated
    #[arg(long = "kind", value_name = "KIND", value_parser = input::one_of::<ItemKind>(&["document", "turn", "entity"]))]
    kinds: Vec<ItemKind>,
    /// Only this collection; can be repeated
    #[arg(long = "collection", value_name = "NAME")]
    collections: Vec<String>,
    /// Only this collection and those below it, as in mira and mira/planner; can be repeated
    #[arg(long = "collection-prefix", value_name = "NAME")]
    collection_prefixes: Vec<String>,
    /// Only sources and turns with this value in their metadata; can be repeated, then all must match
    #[arg(long = "metadata", value_name = "KEY=VALUE", value_parser = input::metadata)]
    metadata: Vec<(String, serde_json::Value)>,
    /// Only items from this time on: a date or an RFC 3339 time
    #[arg(long, value_name = "TIME", value_parser = input::time)]
    after: Option<Timestamp>,
    /// Only items from before this time
    #[arg(long, value_name = "TIME", value_parser = input::time)]
    before: Option<Timestamp>,
    /// Add up to N of the most recently updated sources, whatever they are about
    #[arg(long, value_name = "N", default_value_t = 0, hide_default_value = true)]
    recent: usize,
    /// Take these from this collection and those below it first; can be repeated
    #[arg(long = "recent-collection", value_name = "NAME", requires = "recent")]
    recent_collections: Vec<String>,
    /// Add the metadata of source and turn to every hit; shown with --json
    #[arg(long)]
    with_metadata: bool,
    /// Search this store as well, under a name for its hits; can be repeated. The hits of --store are called main
    #[arg(long = "also", value_name = "NAME=FILE", value_parser = input::named_store)]
    also: Vec<(String, PathBuf)>,
    /// Count how rare a word is over all stores together. The order of the hits of one store then tells how common a word
    /// is in the others
    #[arg(long, requires = "also")]
    shared_statistics: bool,
    /// Print one text for a prompt: hits by conversation and day, with speakers and the dates behind words like last week
    #[arg(long, conflicts_with = "recent")]
    context: bool,
    /// Let a model read the best passages and put them in order; slower. `memoryd models download reranker` gets it first
    #[cfg(feature = "models")]
    #[arg(long)]
    rerank: bool,
}

impl Search {
    pub fn run(mut self, location: &Location, output: Output) -> Result<(), Failure> {
        #[cfg(feature = "models")]
        let rerank = self.rerank;
        #[cfg(not(feature = "models"))]
        let rerank = false;
        let context = self.context;
        let mut others = Vec::new();
        for (name, path) in std::mem::take(&mut self.also) {
            others.push((name, location.open_other(&path)?));
        }
        let statistics = if self.shared_statistics {
            Statistics::Shared
        } else {
            Statistics::Separate
        };
        let query = self.into_query();
        location.with(|store| {
            let mut stores = Federation::new()
                .store("main", store)
                .statistics(statistics);
            for (name, other) in &others {
                stores = stores.store(name, other);
            }
            let search = |query| {
                let models = location.models();
                if others.is_empty() {
                    models.search(store, query, rerank)
                } else {
                    models.search_all(store, &stores, query, rerank)
                }
            };
            if context {
                let rendering = Rendering {
                    budget: query.budget,
                    ..Rendering::default()
                };
                let hits = search(query.for_context())?;
                return output.one(&stores.render(hits, &rendering)?, render::context);
            }
            output.list(&search(query)?, render::hits)
        })
    }

    fn into_query(self) -> Query {
        Query {
            phrasings: self.phrasings.into_iter().map(Into::into).collect(),
            mode: self.mode,
            budget: (!self.no_budget).then_some(self.budget),
            limit: self.limit,
            per_source: self.per_source,
            min_evidence: self.min_evidence,
            min_confidence: self.min_confidence,
            recent: self.recent,
            recent_collections: self.recent_collections,
            metadata: self.with_metadata,
            filter: Filter {
                kinds: self.kinds,
                collections: self.collections,
                collection_prefixes: self.collection_prefixes,
                metadata: self.metadata.into_iter().collect(),
                after: self.after,
                before: self.before,
                ..Filter::default()
            },
            ..Query::new(self.query)
        }
    }
}

/// Show an item with what surrounds it
#[derive(Args)]
pub struct Open {
    /// doc:<source>#<n>, turn:<source>#<n> or entity:<id>, as search prints it
    #[arg(value_name = "REF", value_parser = input::reference)]
    reference: Reference,
}

impl Open {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| output.one(&store.open_item(&self.reference)?, render::item))
    }
}

/// Print a whole document or conversation
///
/// A document is printed as its text and nothing else. With --json it is one document with its title, collection and
/// time, and a conversation is one line per turn.
#[derive(Args)]
pub struct Show {
    /// Id of the source, as `memoryd sources` lists it
    source: String,
    /// Only the turn of the conversation with this key, which `import-chat` gave it
    #[arg(long)]
    key: Option<String>,
}

impl Show {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| {
            let source = store.source(&self.source)?;
            if let Some(key) = &self.key {
                let turn = store.turn(&self.source, key)?;
                return output.list(std::slice::from_ref(&turn), |turns| {
                    render::conversation(&source, turns)
                });
            }
            if source.kind == SourceKind::Document {
                output.one(&store.document(&self.source)?, render::document)
            } else {
                output.list(&store.turns(&self.source)?, |turns| {
                    render::conversation(&source, turns)
                })
            }
        })
    }
}

/// Find the entities a text names
#[derive(Args)]
pub struct Link {
    /// The text to look for names in
    text: String,
}

impl Link {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| output.list(&store.link(&self.text)?, render::mentions))
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Arguments {
        #[command(flatten)]
        search: Search,
    }

    #[test]
    fn the_defaults_are_those_of_the_library() {
        let arguments = Arguments::parse_from(["search", "heron"]);
        assert_eq!(arguments.search.into_query(), Query::new("heron"));
        let arguments = Arguments::parse_from(["search", "heron", "--no-budget"]);
        let expected = Query::new("heron").no_budget();
        assert_eq!(arguments.search.into_query(), expected);
    }
}
