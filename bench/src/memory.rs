//! memoryd as an application would use it: one conversation per session, one turn per message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use memoryd::{
    ChannelWeights, Channels, Entity, Filter, Fusion, ItemKind, Mode, Object, Observation, Options,
    Origin, Query, Reference, Store, Timestamp, Tuning, Turn,
};
use serde::{Deserialize, Serialize};

use crate::data::{Instance, TurnId};
use crate::embed::Reranker;
use crate::metrics::{RANKING_DEPTH, Ranked};

/// Everything about a search that is tuned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub tuning: Tuning,
    pub per_source: usize,
    /// The `k` of a reciprocal rank fusion; a weighted sum of scores, the default of the library, without it.
    pub rrf_k: Option<f64>,
    pub weights: ChannelWeights,
}

impl Settings {
    pub fn fusion(&self) -> Fusion {
        match self.rrf_k {
            Some(k) => Fusion::rrf().k(k),
            None => Fusion::default(),
        }
        .weights(self.weights)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tuning: Tuning::default(),
            per_source: Query::DEFAULT_PER_SOURCE,
            rrf_k: None,
            weights: ChannelWeights::DEFAULT,
        }
    }
}

/// Thresholds that replace those of the settings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gates {
    pub evidence: Option<f64>,
    pub similarity: Option<f64>,
}

impl Gates {
    /// Lets every word in common through, to look at the ranking alone.
    pub const OPEN: Self = Self {
        evidence: Some(0.0),
        similarity: None,
    };
}

/// How much of the ranking is asked for.
#[derive(Clone, Copy, Debug)]
pub enum View {
    /// Deep and without a budget, to measure the order.
    Ranking,
    /// Limit and budget as they are by default.
    Delivered(Mode),
}

/// Where one instance is stored and which turn each reference stands for.
pub struct Memory {
    path: PathBuf,
    turns: HashMap<Reference, TurnId>,
}

impl Memory {
    pub fn create(path: PathBuf, instance: &Instance, tuning: &Tuning) -> Result<(Self, Store)> {
        let store = open(&path, tuning)?;
        let mut turns = HashMap::new();
        for (session, content) in instance.sessions.iter().enumerate() {
            let messages: Vec<Turn> = content
                .turns
                .iter()
                .map(|turn| Turn {
                    author: turn.author.clone(),
                    time: Some(content.time),
                    ..Turn::new(turn.role.as_str(), turn.text.as_str())
                })
                .collect();
            let stored = store.put_turns(source_id(session), &messages)?;
            for (turn, reference) in stored.references.into_iter().enumerate() {
                turns.insert(reference, TurnId { session, turn });
            }
        }
        Ok((Self { path, turns }, store))
    }

    pub fn turn(&self, reference: &Reference) -> Option<TurnId> {
        self.turns.get(reference).copied()
    }

    /// Opens the store again, with other constants.
    pub fn reopen(&self, tuning: &Tuning) -> Result<Store> {
        open(&self.path, tuning)
    }

    /// What the dataset states about its structure: who took part in which session, with the turns as evidence. A
    /// session is named by its date, which is how a question can mention it.
    pub fn add_graph(store: &Store, instance: &Instance) -> Result<()> {
        let mut known: Vec<&str> = Vec::new();
        for (session, content) in instance.sessions.iter().enumerate() {
            let event = format!("session:{session}");
            store.put_entity(&Entity {
                kind: Some("session".to_owned()),
                aliases: vec![written_date(content.time, "%-d %B %Y")?],
                ..Entity::new(&event, written_date(content.time, "%B %-d, %Y")?)
            })?;
            let mut observations = Vec::new();
            for (turn, message) in content.turns.iter().enumerate() {
                let Some(author) = &message.author else {
                    continue;
                };
                let person = format!("person:{author}");
                if !known.contains(&author.as_str()) {
                    known.push(author);
                    store.put_entity(&Entity {
                        kind: Some("person".to_owned()),
                        ..Entity::new(&person, author)
                    })?;
                }
                observations.push(Observation {
                    at: Some(content.time),
                    source: Some(Origin::Item(Reference::Turn {
                        source: source_id(session),
                        n: u32::try_from(turn)?,
                    })),
                    ..Observation::new(person, "took_part_in", Object::entity(&event))
                });
            }
            store.observe(&observations)?;
        }
        Ok(())
    }

    pub fn search(&self, store: &Store, search: &Search<'_>) -> Result<Vec<Ranked>> {
        let defaults = Query::new(search.text);
        let (mode, limit, budget) = match search.view {
            View::Ranking => (Mode::Ask, Some(RANKING_DEPTH), None),
            View::Delivered(mode) => (mode, defaults.limit, defaults.budget),
        };
        let query = Query {
            vector: search.vector.map(<[f32]>::to_vec),
            mode,
            limit,
            budget,
            per_source: search.settings.per_source,
            fusion: search.settings.fusion(),
            channels: search.channels,
            min_evidence: search.gates.evidence,
            min_similarity: search.gates.similarity,
            now: Some(search.now),
            filter: Filter::default(),
            ..defaults
        };
        let hits = match search.reranker {
            Some(reranker) => store.search_reranked(query, reranker, Reranker::DEPTH)?,
            None => store.search(query)?,
        };
        Ok(hits
            .iter()
            .map(|hit| Ranked {
                turn: match hit.kind {
                    ItemKind::Entity => None,
                    _ => self.turns.get(&hit.reference).copied(),
                },
                chars: hit.text.chars().count(),
            })
            .collect())
    }
}

pub struct Search<'a> {
    pub reranker: Option<&'a Reranker>,
    pub text: &'a str,
    pub vector: Option<&'a [f32]>,
    pub now: Timestamp,
    pub channels: Channels,
    pub settings: &'a Settings,
    pub gates: Gates,
    pub view: View,
}

fn open(path: &Path, tuning: &Tuning) -> Result<Store> {
    let options = Options {
        tuning: tuning.clone(),
        ..Options::default()
    };
    Ok(Store::open(path, options)?)
}

/// Says nothing about the content. The ids of LongMemEval would give the evidence away.
fn source_id(session: usize) -> String {
    format!("session-{session}")
}

fn written_date(time: Timestamp, format: &str) -> Result<String> {
    let time = jiff::Timestamp::from_millisecond(time.as_millis())?;
    let date = jiff::tz::Offset::UTC.to_datetime(time).date();
    Ok(date.strftime(format).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locomo;

    #[test]
    fn hits_are_mapped_back_to_turns() {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/locomo.json");
        let dataset = locomo::load(&sample).unwrap();
        let instance = &dataset.instances[0];
        let directory = tempfile::tempdir().unwrap();
        let settings = Settings::default();
        let path = directory.path().join("memory.db");
        let (memory, store) = Memory::create(path, instance, &settings.tuning).unwrap();
        Memory::add_graph(&store, instance).unwrap();
        let find = |text, channels| {
            let search = Search {
                reranker: None,
                text,
                vector: None,
                now: instance.questions[0].time,
                channels,
                settings: &settings,
                gates: Gates::OPEN,
                view: View::Ranking,
            };
            memory.search(&store, &search).unwrap()
        };
        let lexical = Channels {
            lexical: true,
            ..Channels::NONE
        };
        let found = find("weaving", lexical);
        assert_eq!(
            found[0].turn,
            Some(TurnId {
                session: 0,
                turn: 0
            })
        );
        assert_eq!(found[0].chars, 32);
        let graph = Channels {
            graph: true,
            ..Channels::NONE
        };
        assert_eq!(find("What was on 2 May 2024?", graph)[0].turn, None);
    }
}
