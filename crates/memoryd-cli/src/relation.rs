use clap::{Args, Subcommand};
use memoryd::{RelationKind, RelationSpec};

use crate::failure::Failure;
use crate::input;
use crate::languages::NewStore;
use crate::output::Output;
use crate::render;
use crate::store::Location;

#[derive(Subcommand)]
pub enum Relation {
    /// Declare a relation; also applies to facts already stored
    Declare(Declare),
    /// List the declared relations
    List,
}

#[derive(Args)]
pub struct Declare {
    /// Name used in facts, for example lives_in
    name: String,
    /// state: a newer fact replaces the older one; event: every fact counts and fades
    #[arg(value_parser = input::one_of::<RelationKind>(&["state", "event"]), hide_possible_values = true)]
    kind: RelationKind,
    #[arg(long, value_name = "DAYS", help = format!(
        "For events: days after which a fact counts half; {} without it",
        RelationSpec::DEFAULT_HALF_LIFE_DAYS
    ))]
    half_life: Option<f64>,
    #[command(flatten)]
    new: NewStore,
}

impl Relation {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        match self {
            Self::Declare(declare) => declare.run(location, output),
            Self::List => {
                location.with(|store| output.list(&store.relations()?, render::relations))
            }
        }
    }
}

impl Declare {
    fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        let spec = RelationSpec {
            kind: self.kind,
            half_life_days: self.half_life,
            ..RelationSpec::state(&self.name)
        };
        location.create_with(&self.new, |store| {
            store.declare_relation(&spec)?;
            let mut declared = store.relations()?;
            declared.retain(|declared| declared.name == spec.name);
            output.list(&declared, render::relations)
        })
    }
}
