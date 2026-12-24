//! The temporal knowledge graph: entities, observations and the edges derived from them.

mod edges;
mod link;
mod read;
mod types;
mod write;

pub use types::{
    Edge, Entity, EntityInfo, HistoryEntry, Mention, NeighborQuery, Object, Observation, Observed,
    Origin, RelationKind, RelationSpec,
};

pub(crate) use edges::declared_specs;
pub(crate) use link::{links, mentions};
pub(crate) use read::{
    entity, entity_info, evidence, find_entities, history, list, neighbors, observation, strongest,
};
pub(crate) use write::{
    CheckedEntity, CheckedObservations, RemovedFacts, declare_relation, delete_entity,
    delete_observation, merge, observe, put_entity, remove_observations, restore_merge, unmerge,
};
