//! What the tools accept. The doc comments are the descriptions in the schemas.

use memoryd::{
    ItemKind, Mode, NeighborQuery, Object, Query, RelationKind, RelationSpec, Timestamp,
};
use rmcp::schemars::{self, JsonSchema, Schema};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::input;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct Search {
    /// What to look for: a question or a few specific words. Names, identifiers and rare words work best.
    pub query: String,
    /// The same question again, up to 7 times: translated into the other languages that stored text may be in, and in other
    /// words. Each is searched on its own, and the best match with any counts.
    #[serde(default)]
    pub phrasings: Vec<String>,
    /// "ask" is lenient, for a question somebody asked: a hit needs a good part of what the query says. "inject" is
    /// strict, for context nobody asked for: a hit must contain most of what the query says, or most of its rarest words
    /// when it is long.
    #[serde(default)]
    #[schemars(with = "String", extend("enum" = ["ask", "inject"]))]
    pub mode: Mode,
    /// Most characters of text to return, all hits together.
    #[serde(default = "default_budget")]
    pub budget: usize,
    /// Most hits to return. As many as fit into the budget when left out.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Only these kinds of items. All kinds when empty.
    #[serde(default)]
    #[schemars(with = "Vec<String>", extend("items" = {"type": "string", "enum": ["document", "turn", "entity"]}))]
    pub kinds: Vec<ItemKind>,
    /// Only these collections. All collections when empty.
    #[serde(default)]
    pub collections: Vec<String>,
    /// Only these collections and those below them: "mira" stands for "mira" and "mira/planner".
    #[serde(default)]
    pub collection_prefixes: Vec<String>,
    /// Only sources and turns whose metadata has all of these keys with exactly these values.
    #[serde(default)]
    pub metadata: Map<String, Value>,
    /// Only items from this time on: a date (2026-03-01) or an RFC 3339 time.
    #[serde(default, deserialize_with = "time")]
    #[schemars(with = "Option<String>")]
    pub after: Option<Timestamp>,
    /// Only items from before this time: a date or an RFC 3339 time.
    #[serde(default, deserialize_with = "time")]
    #[schemars(with = "Option<String>")]
    pub before: Option<Timestamp>,
    /// Add up to this many of the most recently updated sources, whatever they are about.
    #[serde(default)]
    pub recent: usize,
    /// Take the recent sources from these collections and those below them first.
    #[serde(default)]
    pub recent_collections: Vec<String>,
    /// Return the metadata stored with each source and turn in the structured result.
    #[serde(default)]
    pub with_metadata: bool,
}

fn default_budget() -> usize {
    Query::DEFAULT_BUDGET
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    /// A reference exactly as another tool returned it: doc:<source>#<n>, turn:<source>#<n> or entity:<id>.
    pub reference: String,
    /// Return the complete document or conversation the item belongs to instead of its neighbours. It can be long.
    #[serde(default)]
    pub whole: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct Add {
    /// Id of the document or conversation, chosen by you, for example "decisions/retry-policy". An existing document
    /// with this id is replaced, title and collection included; turns are added to the end of an existing conversation.
    pub id: String,
    /// The complete text of a document, Markdown or plain. Give either this or turns.
    pub text: Option<String>,
    /// Turns of a conversation, oldest first. Give either this or text.
    pub turns: Option<Vec<Turn>>,
    /// A title, shown with every hit and searched.
    pub title: Option<String>,
    /// A label to filter by, for example the name of a project.
    pub collection: Option<String>,
    /// Words by which this should be found later and which the text itself does not have: synonyms, topics, questions it
    /// answers. They are searched and never shown. Replaces earlier hints of this id. Given without text and turns they are
    /// for what is stored under this id, which may then also be the reference of a single passage or turn.
    pub hints: Option<String>,
    /// Anything to keep with the document or conversation, by which a search can filter. Replaces what was there; for a
    /// conversation left out means unchanged.
    pub metadata: Option<Map<String, Value>>,
    /// The conversation consists of exactly these turns afterwards, for a log that was edited or shortened. What is not
    /// among them is deleted.
    #[serde(default)]
    pub replace: bool,
    /// When the document was last changed: a date or an RFC 3339 time. Now if left out. Turns have their own times.
    #[serde(default, deserialize_with = "time")]
    #[schemars(with = "Option<String>")]
    pub time: Option<Timestamp>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct Turn {
    /// "user", "assistant", "tool", "system" or another name.
    pub role: String,
    /// What was said, word for word.
    pub text: String,
    /// Who said it, where the role does not tell.
    pub author: Option<String>,
    /// An id of your own, unique within the conversation. A turn that is stored again under its key replaces the earlier one.
    pub key: Option<String>,
    /// Anything to keep with the turn, by which a search can filter.
    pub metadata: Option<Map<String, Value>>,
    /// When it was said: a date or an RFC 3339 time. A turn with a time is stored only once.
    #[serde(default, deserialize_with = "time")]
    #[schemars(with = "Option<String>")]
    pub time: Option<Timestamp>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Observe {
    /// The facts. Either all are stored or none.
    #[serde(default)]
    pub facts: Vec<Fact>,
    /// Names for entities, where the id is not the name. Needed once for each entity.
    #[serde(default)]
    pub entities: Vec<NamedEntity>,
    /// What relations mean. Needed once for each relation; also applies to facts already stored.
    #[serde(default)]
    pub relations: Vec<Relation>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct NamedEntity {
    /// Id of the entity as facts use it, for example "person:mira". An existing entity with this id gets exactly the
    /// name, kind and aliases given here.
    pub id: String,
    /// The name it is shown under and recognised by in texts, for example "Mira".
    pub name: String,
    /// Other names it is recognised by.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// A label, for example "person".
    pub kind: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct Relation {
    /// Name of the relation as facts use it.
    pub name: String,
    /// "state": a newer fact replaces the older one, as for where somebody lives. "event": every fact counts and fades,
    /// as for meetings. A relation that is not declared is an event.
    #[schemars(with = "String", extend("enum" = ["state", "event"]))]
    pub kind: RelationKind,
    #[schemars(description = format!(
        "For events: days after which a fact counts half. {} if left out.",
        RelationSpec::DEFAULT_HALF_LIFE_DAYS
    ))]
    pub half_life_days: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct Fact {
    /// Id of the entity the fact is about. Created if it does not exist.
    pub subject: String,
    /// Name of the relation, for example "lives_in". Use the same name for the same relation every time.
    pub relation: String,
    /// The other side as text, for example "Port Ellery". Give either this or entity.
    pub value: Option<String>,
    /// The other side as the id of an entity, which is created if it does not exist. Give either this or value.
    pub entity: Option<String>,
    /// When it was true: a date or an RFC 3339 time. Now if left out.
    #[serde(default, deserialize_with = "time")]
    #[schemars(with = "Option<String>")]
    pub at: Option<Timestamp>,
    /// How much the fact counts, more than 0.
    #[serde(default = "default_weight")]
    pub weight: f64,
    /// Where it was found: a reference such as turn:standup#4, or a source id. The fact is deleted together with it.
    pub source: Option<String>,
}

fn default_weight() -> f64 {
    1.0
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = leave_out_instead_of_null)]
pub struct Entity {
    /// "get": name, aliases and attributes. "find": entities by name. "neighbors": the facts that hold, strongest
    /// first. "history": everything one relation went through, with the source of each fact.
    pub action: EntityAction,
    /// Id of the entity; for "find" a name or the start of one.
    pub entity: String,
    /// Name of the relation. Required for "history", a filter for "neighbors".
    pub relation: Option<String>,
    /// For "neighbors": the facts that held at this time, a date or an RFC 3339 time. Now if left out.
    #[serde(default, deserialize_with = "time")]
    #[schemars(with = "Option<String>")]
    pub at: Option<Timestamp>,
    /// Most entities or facts to return, for "find" and "neighbors".
    #[serde(default = "default_facts")]
    pub limit: usize,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum EntityAction {
    Get,
    Find,
    Neighbors,
    History,
}

fn default_facts() -> usize {
    NeighborQuery::DEFAULT_LIMIT
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Forget {
    /// "source" for a document or conversation, "turn" for a single turn, "entity" for an entity.
    pub kind: ForgetKind,
    /// Id of the source or entity, without "doc:", "turn:" or "entity:" and without "#<n>". For a turn its complete
    /// reference, turn:<source>#<n>.
    pub id: String,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum ForgetKind {
    Source,
    Turn,
    Entity,
}

impl Fact {
    pub fn into_observation(self) -> Result<memoryd::Observation, String> {
        let object = match (self.value, self.entity) {
            (Some(text), None) => Object::Value(text),
            (None, Some(id)) => Object::Entity(id),
            _ => {
                return Err(format!(
                    "the fact about {:?} needs either value or entity",
                    self.subject
                ));
            }
        };
        Ok(memoryd::Observation {
            at: self.at,
            weight: self.weight,
            source: self.source.as_deref().map(input::origin),
            ..memoryd::Observation::new(self.subject, self.relation, object)
        })
    }
}

impl From<Relation> for RelationSpec {
    fn from(relation: Relation) -> Self {
        Self {
            kind: relation.kind,
            half_life_days: relation.half_life_days,
            ..Self::state(relation.name)
        }
    }
}

impl From<Turn> for memoryd::Turn {
    fn from(turn: Turn) -> Self {
        Self {
            author: turn.author,
            time: turn.time,
            key: turn.key,
            metadata: turn.metadata.map_or(Value::Null, Value::Object),
            ..Self::new(turn.role, turn.text)
        }
    }
}

fn time<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Timestamp>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|text| input::time(&text))
        .transpose()
        .map_err(serde::de::Error::custom)
}

/// Declares optional parameters as `string` and not as `[string, null]`, which some clients cannot translate for their
/// model.
fn leave_out_instead_of_null(schema: &mut Schema) {
    let properties = schema
        .as_object_mut()
        .and_then(|schema| schema.get_mut("properties"))
        .and_then(Value::as_object_mut);
    for property in properties
        .into_iter()
        .flat_map(Map::values_mut)
        .filter_map(Value::as_object_mut)
    {
        if let Some(Value::Array(types)) = property.get_mut("type") {
            types.retain(|name| name != "null");
            if let [name] = types.as_slice() {
                let name = name.clone();
                property.insert("type".to_owned(), name);
            }
        }
        property.retain(|key, value| key != "default" || !value.is_null());
    }
}
