use std::io::{self, IsTerminal};

use clap::{ArgGroup, Args};
use memoryd::{Object, Observation, Timestamp};

use crate::failure::Failure;
use crate::input::{self, Input};
use crate::languages::NewStore;
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// Store one fact from flags, or many as JSON Lines from stdin
///
/// Without flags, each line of stdin is one fact: {"subject", "relation", "object"} and optionally "at", "weight" and
/// "source". The object is {"value": "…"} or {"entity": "<id>"}, the source {"item": "<ref>"} or {"source": "<id>"}.
/// Either all facts are stored or none.
#[derive(Args)]
#[command(group = ArgGroup::new("object").args(["value", "entity"]))]
pub struct Observe {
    /// Id of the entity the fact is about; created if it does not exist
    #[arg(long, value_name = "ID", requires_all = ["relation", "object"])]
    subject: Option<String>,
    /// Name of the relation, for example lives_in
    #[arg(long, value_name = "NAME", requires = "subject")]
    relation: Option<String>,
    /// The other side as text
    #[arg(long, value_name = "TEXT", requires = "subject")]
    value: Option<String>,
    /// The other side as the id of an entity; created if it does not exist
    #[arg(long, value_name = "ID", requires = "subject")]
    entity: Option<String>,
    /// When it was true: a date or an RFC 3339 time; now without it
    #[arg(long, value_name = "TIME", value_parser = input::time, requires = "subject")]
    at: Option<Timestamp>,
    /// How much it counts; 1 without it
    #[arg(long, value_name = "NUMBER", requires = "subject")]
    weight: Option<f64>,
    /// Where it was found: a reference or a source id; the fact is deleted together with it
    #[arg(long, value_name = "REF|ID", requires = "subject")]
    source: Option<String>,
    /// Delete the fact with exactly these values instead of storing it
    #[arg(long, requires_all = ["subject", "at"], conflicts_with = "languages")]
    remove: bool,
    #[command(flatten)]
    new: NewStore,
}

impl Observe {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        let remove = self.remove;
        let observations = match self.observation() {
            Some(observation) if remove => {
                return location.with(|store| {
                    output.one(&store.delete_observation(&observation)?, render::deleted)
                });
            }
            Some(observation) => vec![observation],
            None if io::stdin().is_terminal() => {
                return Err(Failure::Usage(
                    "nothing to store; pass --subject, --relation and --value or --entity, or JSON Lines on stdin"
                        .to_owned(),
                ));
            }
            None => Input::stdin().json_lines()?,
        };
        location.create_with(&self.new, |store| {
            output.one(&store.observe(&observations)?, render::observed)
        })
    }

    /// The fact given by flags. The rules on the arguments make sure that it is complete or not there at all.
    fn observation(&self) -> Option<Observation> {
        let value = self.value.clone().map(Object::Value);
        let object = value.or_else(|| self.entity.clone().map(Object::Entity))?;
        let (subject, relation) = (self.subject.as_ref()?, self.relation.as_ref()?);
        let mut observation = Observation::new(subject, relation, object);
        observation.at = self.at;
        observation.weight = self.weight.unwrap_or(observation.weight);
        observation.source = self.source.as_deref().map(input::origin);
        Some(observation)
    }
}
