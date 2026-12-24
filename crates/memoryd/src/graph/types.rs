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

    /// Sets [`kind`](Self::kind).
    pub fn kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = Some(kind.into());
        self
    }

    /// Sets [`aliases`](Self::aliases).
    pub fn aliases<T: Into<String>>(mut self, aliases: impl IntoIterator<Item = T>) -> Self {
        self.aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    /// Sets [`attrs`](Self::attrs).
    pub fn attrs(mut self, attrs: impl Into<Value>) -> Self {
        self.attrs = attrs.into();
        self
    }
}

/// An entity as stored, together with the entities merged into it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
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
#[non_exhaustive]
pub enum Object {
    /// Another entity, by id.
    Entity(String),
    /// A literal, not empty.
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
#[non_exhaustive]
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
/// let observation = Observation::new("person:mira", "works_on", Object::entity("project:heron"))
///     .at("2026-03-02T09:00:00Z".parse()?)
///     .source(Origin::Item(reference));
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
    /// How much the observation counts, more than zero and at most [`MAX_WEIGHT`](Self::MAX_WEIGHT).
    #[serde(default = "default_weight")]
    pub weight: f64,
    /// Where it was found.
    pub source: Option<Origin>,
}

fn default_weight() -> f64 {
    1.0
}

impl Observation {
    /// The largest weight. Sums of any number of observations stay finite and exact enough.
    pub const MAX_WEIGHT: f64 = 1e12;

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

    /// Sets [`at`](Self::at).
    pub fn at(mut self, time: Timestamp) -> Self {
        self.at = Some(time);
        self
    }

    /// Sets [`weight`](Self::weight).
    pub fn weight(mut self, weight: f64) -> Self {
        self.weight = weight;
        self
    }

    /// Sets [`source`](Self::source).
    pub fn source(mut self, origin: Origin) -> Self {
        self.source = Some(origin);
        self
    }
}

/// What a call to [`observe`](crate::Store::observe) did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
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
#[non_exhaustive]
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
    /// For events: the number of days after which an observation counts half, one year if `None`. States do not fade.
    pub half_life_days: Option<f64>,
}

impl RelationSpec {
    /// The half-life in days of an event that is not declared or declared without one.
    pub const DEFAULT_HALF_LIFE_DAYS: f64 = 365.0;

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
#[non_exhaustive]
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
#[non_exhaustive]
pub struct HistoryEntry {
    /// The fact.
    pub edge: Edge,
    /// The observations behind it, oldest first, as they were made.
    pub observations: Vec<Observation>,
}

/// Restricts [`neighbors`](crate::Store::neighbors).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
            limit: Self::DEFAULT_LIMIT,
        }
    }
}

impl NeighborQuery {
    /// The [`limit`](Self::limit) of [`NeighborQuery::default`].
    pub const DEFAULT_LIMIT: usize = 20;

    /// Sets [`relation`](Self::relation).
    pub fn relation(mut self, relation: impl Into<String>) -> Self {
        self.relation = Some(relation.into());
        self
    }

    /// Sets [`at`](Self::at).
    pub fn at(mut self, time: Timestamp) -> Self {
        self.at = Some(time);
        self
    }

    /// Sets [`limit`](Self::limit).
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

/// An entity named in a text. A name several entities share gives one mention for each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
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
