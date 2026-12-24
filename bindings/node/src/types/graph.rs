use memoryd::{Error, Result};
use napi_derive::napi;
use serde_json::Value;

use super::{all, name, parse, set, set_whole, unknown_variant};
use crate::value::{Date, Json};

/// A person, a project, a place: anything facts are stated about.
#[napi(object, object_to_js = false)]
pub struct Entity {
    /// Chosen by the caller, for example `person:mira`.
    pub id: String,
    /// A free label, for example `person`.
    pub kind: Option<String>,
    /// The name it is shown under and linked by.
    pub name: String,
    /// Other names it is linked by.
    pub aliases: Option<Vec<String>>,
    /// Any JSON data to keep with it. Not searched.
    #[napi(ts_type = "unknown")]
    pub attrs: Option<Json>,
}

impl From<Entity> for memoryd::Entity {
    fn from(entity: Entity) -> Self {
        Self {
            kind: entity.kind,
            aliases: entity.aliases.unwrap_or_default(),
            attrs: entity.attrs.map_or(Value::Null, |attrs| attrs.0),
            ..Self::new(entity.id, entity.name)
        }
    }
}

/// An entity as stored, together with the entities merged into it.
#[napi(object, object_from_js = false)]
pub struct EntityInfo {
    /// The id of the entity that was kept.
    pub id: String,
    /// Its kind, or the first one found among the merged entities.
    pub kind: Option<String>,
    /// Its name.
    pub name: String,
    /// Its aliases and the names and aliases of the merged entities.
    pub aliases: Vec<String>,
    /// Its attributes; keys it does not have are filled from the merged entities. `null` if there are none.
    #[napi(ts_type = "unknown")]
    pub attrs: Value,
    /// Ids of the entities merged into it.
    pub merged: Vec<String>,
}

impl From<memoryd::EntityInfo> for EntityInfo {
    fn from(entity: memoryd::EntityInfo) -> Self {
        Self {
            id: entity.id,
            kind: entity.kind,
            name: entity.name,
            aliases: entity.aliases,
            attrs: entity.attrs,
            merged: entity.merged,
        }
    }
}

/// What a fact is about besides its subject: another entity, by id, or a literal value that is not empty.
#[napi(discriminant = "kind", discriminant_case = "lowercase")]
pub enum FactObject {
    Entity { id: String },
    Value { value: String },
}

impl From<FactObject> for memoryd::Object {
    fn from(object: FactObject) -> Self {
        match object {
            FactObject::Entity { id } => Self::Entity(id),
            FactObject::Value { value } => Self::Value(value),
        }
    }
}

impl From<memoryd::Object> for FactObject {
    fn from(object: memoryd::Object) -> Self {
        match object {
            memoryd::Object::Entity(id) => Self::Entity { id },
            memoryd::Object::Value(value) => Self::Value { value },
            _ => unknown_variant(),
        }
    }
}

/// Where a fact was found: a passage or a turn, by reference, or a source as a whole, by id. The fact is removed
/// together with it. Search follows an item from the entity to the text.
#[napi(discriminant = "kind", discriminant_case = "lowercase")]
pub enum Origin {
    Item { reference: String },
    Source { id: String },
}

impl TryFrom<Origin> for memoryd::Origin {
    type Error = Error;

    fn try_from(origin: Origin) -> Result<Self> {
        Ok(match origin {
            Origin::Item { reference } => Self::Item(reference.parse()?),
            Origin::Source { id } => Self::Source(id),
        })
    }
}

impl From<memoryd::Origin> for Origin {
    fn from(origin: memoryd::Origin) -> Self {
        match origin {
            memoryd::Origin::Item(reference) => Self::Item {
                reference: reference.to_string(),
            },
            memoryd::Origin::Source(id) => Self::Source { id },
            _ => unknown_variant(),
        }
    }
}

/// A fact as it was seen at some time: the only way facts enter the graph.
#[napi(object)]
pub struct Observation {
    /// The entity the fact is about, by id. Created if it does not exist.
    pub subject: String,
    /// The name of the relation.
    pub relation: String,
    /// The other side. An entity is created if it does not exist.
    pub object: FactObject,
    /// When the fact was true. Without it, the time of the call.
    #[napi(ts_type = "Date")]
    pub at: Option<Date>,
    /// How much the observation counts, more than zero and at most 1e12. Without it, all count the same.
    pub weight: Option<f64>,
    /// Where it was found.
    pub source: Option<Origin>,
}

impl TryFrom<Observation> for memoryd::Observation {
    type Error = Error;

    fn try_from(observation: Observation) -> Result<Self> {
        let mut o = Self::new(
            observation.subject,
            observation.relation,
            observation.object.into(),
        );
        o.at = observation.at.map(TryInto::try_into).transpose()?;
        set(&mut o.weight, observation.weight);
        o.source = observation.source.map(TryInto::try_into).transpose()?;
        Ok(o)
    }
}

impl From<memoryd::Observation> for Observation {
    fn from(observation: memoryd::Observation) -> Self {
        Self {
            subject: observation.subject,
            relation: observation.relation,
            object: observation.object.into(),
            at: observation.at.map(Into::into),
            weight: Some(observation.weight),
            source: observation.source.map(Into::into),
        }
    }
}

/// What a call to `observe` did.
#[napi(object, object_from_js = false)]
pub struct Observed {
    /// Observations written.
    pub added: f64,
    /// Observations that were already stored exactly like this.
    pub unchanged: f64,
    /// Entities that did not exist. They got their id as name.
    pub entities_created: Vec<String>,
    /// Literal objects the redaction changed.
    pub redacted: f64,
}

impl From<memoryd::Observed> for Observed {
    fn from(observed: memoryd::Observed) -> Self {
        Self {
            added: observed.added as f64,
            unchanged: observed.unchanged as f64,
            entities_created: observed.entities_created,
            redacted: observed.redacted as f64,
        }
    }
}

/// The meaning of a relation.
#[napi(object)]
pub struct RelationSpec {
    /// The name used in observations.
    pub name: String,
    /// State or event.
    #[napi(ts_type = "RelationKind")]
    pub kind: String,
    /// For events: the number of days after which an observation counts half. What is left out has the default of the
    /// library. States do not fade.
    pub half_life_days: Option<f64>,
}

impl TryFrom<RelationSpec> for memoryd::RelationSpec {
    type Error = Error;

    fn try_from(spec: RelationSpec) -> Result<Self> {
        Ok(Self {
            kind: parse("relation.kind", spec.kind)?,
            half_life_days: spec.half_life_days,
            ..Self::state(spec.name)
        })
    }
}

impl From<memoryd::RelationSpec> for RelationSpec {
    fn from(spec: memoryd::RelationSpec) -> Self {
        Self {
            name: spec.name,
            kind: name(&spec.kind),
            half_life_days: spec.half_life_days,
        }
    }
}

/// A fact as the graph knows it: all observations with the same subject, relation and object, or for a state those of
/// one period.
#[napi(object, object_from_js = false)]
pub struct Edge {
    /// Id of the subject.
    pub subject: String,
    /// Name of the subject.
    pub subject_name: String,
    /// The relation.
    pub relation: String,
    /// The other side.
    pub object: FactObject,
    /// Name of the object when it is an entity.
    pub object_name: Option<String>,
    /// Number of observations.
    pub count: f64,
    /// Sum of the weights, for events each faded to the time asked for.
    pub weight: f64,
    /// The first observation.
    #[napi(ts_type = "Date")]
    pub valid_from: Date,
    /// The latest observation.
    #[napi(ts_type = "Date")]
    pub last_seen: Date,
    /// When a newer state closed this one; missing while it holds.
    #[napi(ts_type = "Date")]
    pub valid_to: Option<Date>,
}

impl From<memoryd::Edge> for Edge {
    fn from(edge: memoryd::Edge) -> Self {
        Self {
            subject: edge.subject,
            subject_name: edge.subject_name,
            relation: edge.relation,
            object: edge.object.into(),
            object_name: edge.object_name,
            count: edge.count as f64,
            weight: edge.weight,
            valid_from: edge.valid_from.into(),
            last_seen: edge.last_seen.into(),
            valid_to: edge.valid_to.map(Into::into),
        }
    }
}

/// One state a relation went through, or for events one object it was observed with.
#[napi(object, object_from_js = false)]
pub struct HistoryEntry {
    /// The fact.
    pub edge: Edge,
    /// The observations behind it, oldest first, as they were made.
    pub observations: Vec<Observation>,
}

impl From<memoryd::HistoryEntry> for HistoryEntry {
    fn from(entry: memoryd::HistoryEntry) -> Self {
        Self {
            edge: entry.edge.into(),
            observations: all(entry.observations),
        }
    }
}

/// Restricts `neighbors`. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
pub struct NeighborQuery {
    /// Only this relation.
    pub relation: Option<String>,
    /// The facts and weights as of this time; now by default.
    #[napi(ts_type = "Date")]
    pub at: Option<Date>,
    /// At most this many edges.
    pub limit: Option<f64>,
}

impl TryFrom<NeighborQuery> for memoryd::NeighborQuery {
    type Error = Error;

    fn try_from(query: NeighborQuery) -> Result<Self> {
        let mut q = Self {
            relation: query.relation,
            at: query.at.map(TryInto::try_into).transpose()?,
            ..Self::default()
        };
        set_whole(&mut q.limit, "limit", query.limit)?;
        Ok(q)
    }
}

/// An entity named in a text. A name several entities share gives one mention for each.
#[napi(object, object_from_js = false)]
pub struct Mention {
    /// Id of the entity.
    pub entity: String,
    /// Name of the entity.
    pub name: String,
    /// The words of the text that matched.
    pub text: String,
    /// Where they start, in Unicode code points. A JavaScript string counts UTF-16 units: `[...text].slice(start, end)`
    /// gives the words.
    pub start: f64,
    /// Where they end, in Unicode code points.
    pub end: f64,
}

impl From<memoryd::Mention> for Mention {
    fn from(mention: memoryd::Mention) -> Self {
        Self {
            entity: mention.entity,
            name: mention.name,
            text: mention.text,
            start: mention.start as f64,
            end: mention.end as f64,
        }
    }
}
