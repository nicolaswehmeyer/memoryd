use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Reference, Timestamp};

/// A person, a project, a place: anything facts are stated about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    /// Chosen by the caller, for example `person:mira`.
    pub id: String,
    /// A free label, for example `person`.
    pub kind: Option<String>,
    /// The name it is shown under and linked by.
    pub name: String,
    /// Other names it is linked by.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Anything the caller wants to keep with it. Not searched.
    #[serde(default)]
    pub attrs: Value,
}

impl Entity {
    /// An entity with nothing but an id and a name.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: None,
            name: name.into(),
            aliases: Vec::new(),
            attrs: Value::Null,
        }
    }
}

/// An entity as stored, together with the entities merged into it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntityInfo {
    /// The id of the entity that was kept.
    pub id: String,
    /// Its kind, or the first one found among the merged entities.
    pub kind: Option<String>,
    /// Its name.
    pub name: String,
    /// Its aliases and the names and aliases of the merged entities.
    pub aliases: Vec<String>,
    /// Its attributes; keys it does not have are filled from the merged entities.
    pub attrs: Value,
    /// Ids of the entities merged into it.
    pub merged: Vec<String>,
}

/// What a fact is about besides its subject.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Object {
    /// Another entity, by id.
    Entity(String),
    /// A literal.
    Value(String),
}

impl Object {
    /// Another entity.
    pub fn entity(id: impl Into<String>) -> Self {
        Self::Entity(id.into())
    }

    /// A literal.
    pub fn value(text: impl Into<String>) -> Self {
        Self::Value(text.into())
    }
}

/// Where a fact was found. The fact is removed together with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// A passage or a turn. Search follows it from the entity to the text.
    Item(Reference),
    /// A source as a whole, by id.
    Source(String),
}

/// A fact as it was seen at some time: the only way facts enter the graph.
///
/// ```
/// use memoryd::{Object, Observation, Origin, Reference};
///
/// let reference: Reference = "turn:standup-12#4".parse()?;
/// let observation = Observation {
///     at: Some("2026-03-02T09:00:00Z".parse()?),
///     source: Some(Origin::Item(reference)),
///     ..Observation::new("person:mira", "works_on", Object::entity("project:heron"))
/// };
/// # assert_eq!(observation.weight, 1.0);
/// # Ok::<(), memoryd::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    /// The entity the fact is about, by id. Created if it does not exist.
    pub subject: String,
    /// The name of the relation.
    pub relation: String,
    /// The other side. An entity is created if it does not exist.
    pub object: Object,
    /// When the fact was true. Without it, the time of the call.
    pub at: Option<Timestamp>,
    /// How much the observation counts, more than zero.
    #[serde(default = "default_weight")]
    pub weight: f64,
    /// Where it was found.
    pub source: Option<Origin>,
}

fn default_weight() -> f64 {
    1.0
}

impl Observation {
    /// An observation of weight 1, made now, without a source.
    pub fn new(subject: impl Into<String>, relation: impl Into<String>, object: Object) -> Self {
        Self {
            subject: subject.into(),
            relation: relation.into(),
            object,
            at: None,
            weight: default_weight(),
            source: None,
        }
    }
}

/// What a call to [`observe`](crate::Store::observe) did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observed {
    /// Observations written.
    pub added: usize,
    /// Observations that were already stored exactly like this.
    pub unchanged: usize,
    /// Entities that did not exist. They got their id as name.
    pub entities_created: Vec<String>,
    /// Literal objects the redaction changed.
    pub redacted: usize,
}

/// How observations of a relation relate to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelationKind {
    /// Holds until something else is observed: where somebody lives, the status of a project. A newer observation with
    /// another object closes the older one.
    State,
    /// Happens again and again: a mention, a meeting. Every observation counts and fades with the half-life.
    Event,
}

/// The meaning of a relation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RelationSpec {
    /// The name used in observations.
    pub name: String,
    /// State or event.
    pub kind: RelationKind,
    /// For events: the number of days after which an observation counts half. One year if `None`. States do not fade.
    pub half_life_days: Option<f64>,
}

impl RelationSpec {
    /// A relation that holds until something else is observed.
    pub fn state(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: RelationKind::State,
            half_life_days: None,
        }
    }

    /// A relation whose observations fade; half after `half_life_days`.
    pub fn event(name: impl Into<String>, half_life_days: f64) -> Self {
        Self {
            name: name.into(),
            kind: RelationKind::Event,
            half_life_days: Some(half_life_days),
        }
    }
}

/// A fact as the graph knows it: all observations with the same subject, relation and object, or for a state those of
/// one period.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    /// Id of the subject.
    pub subject: String,
    /// Name of the subject.
    pub subject_name: String,
    /// The relation.
    pub relation: String,
    /// The other side.
    pub object: Object,
    /// Name of the object when it is an entity.
    pub object_name: Option<String>,
    /// Number of observations.
    pub count: u64,
    /// Sum of the weights, for events each faded to the time asked for.
    pub weight: f64,
    /// The first observation.
    pub valid_from: Timestamp,
    /// The latest observation.
    pub last_seen: Timestamp,
    /// When a newer state closed this one; `None` while it holds.
    pub valid_to: Option<Timestamp>,
}

/// One state a relation went through, or for events one object it was observed with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// The fact.
    pub edge: Edge,
    /// The observations behind it, oldest first, as they were made.
    pub observations: Vec<Observation>,
}

/// Restricts [`neighbors`](crate::Store::neighbors).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NeighborQuery {
    /// Only this relation.
    pub relation: Option<String>,
    /// The facts and weights as of this time; now if `None`.
    pub at: Option<Timestamp>,
    /// At most this many edges.
    pub limit: usize,
}

impl Default for NeighborQuery {
    fn default() -> Self {
        Self {
            relation: None,
            at: None,
            limit: 20,
        }
    }
}

/// An entity named in a text. A name several entities share gives one mention for each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mention {
    /// Id of the entity.
    pub entity: String,
    /// Name of the entity.
    pub name: String,
    /// The words of the text that matched.
    pub text: String,
    /// Where they start, in Unicode scalar values.
    pub start: usize,
    /// Where they end, in Unicode scalar values.
    pub end: usize,
}
