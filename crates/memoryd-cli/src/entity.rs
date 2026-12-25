use clap::{Args, Subcommand};
use memoryd::{NeighborQuery, Store, Timestamp};
use serde_json::Value;

use crate::failure::Failure;
use crate::input;
use crate::languages::NewStore;
use crate::output::Output;
use crate::render;
use crate::store::Location;

#[derive(Subcommand)]
pub enum Entity {
    /// Store an entity, replacing name, kind, aliases and attributes of the one with this id
    Put(Put),
    /// Show an entity
    Get(Id),
    /// Find entities by the start of a word in a name or alias
    Find(Find),
    /// List entities in the order of their ids
    List(List),
    /// List the facts about an entity that hold, strongest first
    Neighbors(Neighbors),
    /// Show what a relation of an entity went through, oldest first
    History(History),
    /// Declare two entities to be the same
    Merge(Merge),
    /// Make a merged entity independent again
    Unmerge(Id),
    /// Delete an entity and every fact about it; text that names it stays
    Delete(Id),
}

#[derive(Args)]
pub struct Id {
    /// Id of the entity
    id: String,
}

#[derive(Args)]
pub struct Put {
    /// Id of the entity, for example person:mira
    id: String,
    /// The name it is shown under and recognised by in texts
    #[arg(long, value_name = "NAME")]
    name: String,
    /// A label, for example person
    #[arg(long, value_name = "KIND")]
    kind: Option<String>,
    /// Another name it is recognised by; can be repeated
    #[arg(long = "alias", value_name = "NAME")]
    aliases: Vec<String>,
    /// Anything to keep with it, as JSON; not searched
    #[arg(long, value_name = "JSON", value_parser = json)]
    attrs: Option<Value>,
    #[command(flatten)]
    new: NewStore,
}

fn json(text: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str(text)
}

#[derive(Args)]
pub struct List {
    /// Only entities behind this id, to continue a listing
    #[arg(long, value_name = "ID")]
    after: Option<String>,
    /// At most this many; all without it
    #[arg(long, value_name = "N")]
    limit: Option<usize>,
}

#[derive(Args)]
pub struct Find {
    /// A name or the start of one
    query: String,
    /// Most entities to return
    #[arg(long, value_name = "N", default_value_t = 20)]
    limit: usize,
}

#[derive(Args)]
pub struct Neighbors {
    /// Id of the entity
    id: String,
    /// Only this relation
    #[arg(long, value_name = "NAME")]
    relation: Option<String>,
    /// The facts that held at this time: a date or an RFC 3339 time; now without it
    #[arg(long, value_name = "TIME", value_parser = input::time)]
    at: Option<Timestamp>,
    /// Most facts to return
    #[arg(long, value_name = "N", default_value_t = NeighborQuery::DEFAULT_LIMIT)]
    limit: usize,
}

#[derive(Args)]
pub struct History {
    /// Id of the entity
    id: String,
    /// Name of the relation
    relation: String,
}

#[derive(Args)]
pub struct Merge {
    /// Id of the entity to keep
    keep: String,
    /// Id of the entity that is the same
    duplicate: String,
}

impl Put {
    fn run_on(&self, store: &Store, output: Output) -> Result<(), Failure> {
        store.put_entity(&memoryd::Entity {
            kind: self.kind.clone(),
            aliases: self.aliases.clone(),
            attrs: self.attrs.clone().unwrap_or_default(),
            ..memoryd::Entity::new(&self.id, &self.name)
        })?;
        output.one(&store.entity(&self.id)?, render::entity)
    }
}

impl Entity {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        match self {
            Self::Put(put) => location.create_with(&put.new, |store| put.run_on(store, output)),
            other => location.with(|store| other.run_on(store, output)),
        }
    }

    fn run_on(self, store: &Store, output: Output) -> Result<(), Failure> {
        match self {
            Self::Put(put) => put.run_on(store, output),
            Self::Get(Id { id }) => output.one(&store.entity(&id)?, render::entity),
            Self::Find(Find { query, limit }) => {
                output.list(&store.find_entities(&query, limit)?, render::entities)
            }
            Self::List(List { after, limit }) => {
                let limit = limit.unwrap_or(usize::MAX);
                let entities = store.entities(after.as_deref(), limit)?;
                output.list(&entities, render::entities)
            }
            Self::Neighbors(neighbors) => {
                let query = NeighborQuery {
                    relation: neighbors.relation,
                    at: neighbors.at,
                    ..NeighborQuery::default().limit(neighbors.limit)
                };
                output.list(&store.neighbors(&neighbors.id, &query)?, render::edges)
            }
            Self::History(History { id, relation }) => {
                output.list(&store.history(&id, &relation)?, render::history)
            }
            Self::Merge(Merge { keep, duplicate }) => {
                store.merge(&keep, &duplicate)?;
                output.one(&store.entity(&keep)?, render::entity)
            }
            Self::Unmerge(Id { id }) => {
                store.unmerge(&id)?;
                output.one(&store.entity(&id)?, render::entity)
            }
            Self::Delete(Id { id }) => output.one(&store.delete_entity(&id)?, render::deleted),
        }
    }
}
