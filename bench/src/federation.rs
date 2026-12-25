//! What it costs to search two stores instead of one with everything in it.

use std::collections::HashMap;

use anyhow::Result;
use memoryd::{Federation, Hit, Mode, Options, Query, Statistics, Store, Turn};

use crate::data::{Dataset, Instance, Question, TurnId};
use crate::embed::Embedder;
use crate::metrics::{Metrics, RANKING_DEPTH, Ranked, delivered, means, ranking};

/// Which of two stores a turn goes to.
#[derive(Clone, Copy)]
struct Division {
    name: &'static str,
    is_second: fn(session: usize, turn: usize) -> bool,
}

const DIVISIONS: [Division; 3] = [
    Division {
        name: "every other session",
        is_second: |session, _| session % 2 == 1,
    },
    Division {
        name: "one session of ten",
        is_second: |session, _| session % 10 == 9,
    },
    // As when some turns of a conversation are private.
    Division {
        name: "one turn of three",
        is_second: |_, turn| turn % 3 == 2,
    },
];

const NAMES: [&str; 2] = ["first", "second"];

struct Divided {
    stores: [Store; 2],
    turns: HashMap<(usize, String), TurnId>,
    _directory: tempfile::TempDir,
}

impl Divided {
    fn new(instance: &Instance, is_second: fn(usize, usize) -> bool) -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let open = |name: &str| Store::open(directory.path().join(name), Options::default());
        let stores = [open("first.db")?, open("second.db")?];
        let mut turns = HashMap::new();
        for (session, content) in instance.sessions.iter().enumerate() {
            for (index, store) in stores.iter().enumerate() {
                let (ids, messages): (Vec<TurnId>, Vec<Turn>) = content
                    .turns
                    .iter()
                    .enumerate()
                    .filter(|(turn, _)| is_second(session, *turn) == (index == 1))
                    .map(|(turn, message)| {
                        let stored = Turn {
                            author: message.author.clone(),
                            time: Some(content.time),
                            ..Turn::new(message.role.as_str(), message.text.as_str())
                        };
                        (TurnId { session, turn }, stored)
                    })
                    .unzip();
                if messages.is_empty() {
                    continue;
                }
                let stored = store.put_turns(format!("session-{session}"), &messages)?;
                for (reference, id) in stored.references.iter().zip(ids) {
                    turns.insert((index, reference.to_string()), id);
                }
            }
        }
        Ok(Self {
            stores,
            turns,
            _directory: directory,
        })
    }

    fn ranked(&self, hits: &[Hit]) -> Vec<Ranked> {
        let turn = |hit: &Hit| {
            let store = usize::from(hit.store.as_deref() == Some(NAMES[1]));
            self.turns.get(&(store, hit.reference.to_string())).copied()
        };
        hits.iter()
            .map(|hit| Ranked {
                turn: turn(hit),
                chars: hit.text.chars().count(),
            })
            .collect()
    }

    fn measure(
        &self,
        question: &Question,
        vector: Option<Vec<f32>>,
        search: impl Fn(Query) -> memoryd::Result<Vec<Hit>>,
    ) -> Result<Metrics> {
        let query = Query {
            vector,
            ..Query::new(question.text.as_str()).now(question.time)
        };
        let deep = search(query.clone().limit(RANKING_DEPTH).no_budget())?;
        let mut metrics = ranking(question, &self.ranked(&deep));
        for (mode, name) in [(Mode::Ask, "ask"), (Mode::Inject, "inject")] {
            let hits = search(query.clone().mode(mode))?;
            metrics.extend(delivered(question, &self.ranked(&hits), name));
        }
        Ok(metrics)
    }
}

/// Prints a table for every dataset.
pub fn run(datasets: &[Dataset], embedder: Option<&Embedder>) -> Result<()> {
    for dataset in datasets {
        println!("\n### {}\n", dataset.name);
        println!(
            "| stores | sessions all@5 | turns share@10 | turns nDCG@10 | share in 4000 characters | injected any |"
        );
        println!("|---|---:|---:|---:|---:|---:|");
        let everything = Division {
            name: "one",
            is_second: |_, _| false,
        };
        row(dataset, embedder, everything, None)?;
        for division in DIVISIONS {
            for statistics in [Statistics::Separate, Statistics::Shared] {
                row(dataset, embedder, division, Some(statistics))?;
            }
        }
    }
    Ok(())
}

fn row(
    dataset: &Dataset,
    embedder: Option<&Embedder>,
    division: Division,
    statistics: Option<Statistics>,
) -> Result<()> {
    let mut all = Vec::new();
    for instance in &dataset.instances {
        let divided = Divided::new(instance, division.is_second)?;
        if let Some(embedder) = embedder {
            for store in &divided.stores {
                if store.stats()?.passages > 0 {
                    embedder.embed_store(store)?;
                }
            }
        }
        for question in &instance.questions {
            if [crate::data::UNANSWERABLE, crate::locomo::ADVERSARIAL]
                .contains(&question.kind.as_str())
            {
                continue;
            }
            let vector = embedder
                .map(|embedder| embedder.embed(&question.text))
                .transpose()?;
            let [first, second] = &divided.stores;
            let both = Federation::new()
                .store(NAMES[0], first)
                .store(NAMES[1], second);
            all.push(match statistics {
                None => divided.measure(question, vector, |query| first.search(query))?,
                Some(statistics) => {
                    let both = both.statistics(statistics);
                    divided.measure(question, vector, |query| both.search(query))?
                }
            });
        }
    }
    let means = means(&all);
    let of = |name: &str| means.get(name).copied().unwrap_or(f64::NAN);
    println!(
        "| {}{} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
        division.name,
        match statistics {
            None => "",
            Some(Statistics::Shared) => ", shared numbers",
            Some(_) => ", separate numbers",
        },
        of("session.all@5"),
        of("turn.share@10"),
        of("turn.ndcg@10"),
        of("ask.turn.share"),
        of("inject.turn.any"),
    );
    Ok(())
}
