//! Searches the constants on the development half of the questions.
//!
//! Coordinate descent: one constant after the other takes the value of its grid with the best objective while the rest
//! stays as it is, until a pass changes nothing. A value replaces the current one only if
//!
//! - it is the closest to the current value among those within [`TIE`] of the best,
//! - the mean objective of the two benchmarks rises by at least [`MIN_GAIN`],
//! - neither benchmark loses more than [`MAX_LOSS`], and
//! - each fixture of the repository loses at most one question compared with the start.
//!
//! The gates come last, because they do not change the order.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, anyhow};
use memoryd::{Mode, PassageSizes};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::arm::Arm;
use crate::data::{Dataset, Split};
use crate::embed::{Embedder, Model};
use crate::fixture::{self, CORPORA};
use crate::memory::{Gates, Memory, Settings, View};
use crate::metrics::{Metrics, delivered, flag, means, ranking};
use crate::provenance::Provenance;
use crate::run::{Probe, foreign_question};

const MIN_GAIN: f64 = 0.002;
const MAX_LOSS: f64 = 0.002;
/// One of the answerable questions of each corpus in [`CORPORA`], of which there are 80 and 22.
const FIXTURE_LOSS: [f64; 2] = [1.0 / 80.0 + 1e-9, 1.0 / 22.0 + 1e-9];
/// Share of the questions a corpus knows nothing about that must bring up nothing in `Mode::Inject`. Text nobody asked for
/// costs more when it is wrong than when it is missing.
const INJECT_SILENCE: f64 = 0.95;
const NO_PREFIXES: f64 = 100.0;
const MAX_PASSES: usize = 4;
/// Values this close to the best one count as equal, and the one with the fewest steps on the grid from the current value is
/// taken. The benchmarks cannot tell them apart, so there is no reason to go further.
const TIE: f64 = 0.001;
/// How much recall the gate of `Mode::Ask` may cost on any corpus.
const ASK_LOSS: f64 = 0.01;

struct Parameter {
    name: &'static str,
    grid: &'static [f64],
    get: fn(&Settings) -> f64,
    set: fn(&mut Settings, f64),
}

impl Parameter {
    /// Every value of the grid with its distance from the current one in steps, and the settings with it.
    fn candidates(&self, settings: &Settings) -> impl Iterator<Item = (f64, usize, Settings)> {
        let value = (self.get)(settings);
        let current = self.grid.partition_point(|other| *other < value);
        self.grid.iter().enumerate().map(move |(index, &value)| {
            let mut settings = settings.clone();
            (self.set)(&mut settings, value);
            (value, index.abs_diff(current), settings)
        })
    }
}

const RANKING: [Parameter; 9] = [
    Parameter {
        name: "length_penalty",
        grid: &[0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.75, 0.9],
        get: |s| s.tuning.length_penalty,
        set: |s, value| s.tuning.length_penalty = value,
    },
    Parameter {
        name: "saturation",
        grid: &[0.4, 0.6, 0.9, 1.2, 1.5, 2.0, 3.0],
        get: |s| s.tuning.saturation,
        set: |s, value| s.tuning.saturation = value,
    },
    // Also the floor of the evidence: with more than a half, a word in most passages would count as evidence.
    Parameter {
        name: "common_term_share",
        grid: &[0.05, 0.1, 0.15, 0.25, 0.4],
        get: |s| s.tuning.common_term_share,
        set: |s, value| s.tuning.common_term_share = value,
    },
    Parameter {
        name: "max_query_terms",
        grid: &[4.0, 6.0, 8.0, 12.0, 16.0, 24.0],
        get: |s| s.tuning.max_query_terms as f64,
        set: |s, value| s.tuning.max_query_terms = value as usize,
    },
    // The last value stands for no prefixes at all.
    Parameter {
        name: "min_prefix_chars",
        grid: &[3.0, 4.0, 5.0, 6.0, NO_PREFIXES],
        get: |s| s.tuning.min_prefix_chars.map_or(NO_PREFIXES, |n| n as f64),
        set: |s, value| {
            s.tuning.min_prefix_chars = (value < NO_PREFIXES).then_some(value as usize);
        },
    },
    Parameter {
        name: "prefix_weight",
        grid: &[0.0, 0.1, 0.25, 0.5, 0.75, 1.0],
        get: |s| s.tuning.prefix_weight,
        set: |s, value| s.tuning.prefix_weight = value,
    },
    Parameter {
        name: "columns.exact",
        grid: &[0.5, 1.0, 2.0, 3.0, 4.0],
        get: |s| s.tuning.columns.exact,
        set: |s, value| s.tuning.columns.exact = value,
    },
    Parameter {
        name: "columns.author",
        grid: &[0.1, 0.25, 0.5, 1.0, 2.0, 4.0],
        get: |s| s.tuning.columns.author,
        set: |s, value| s.tuning.columns.author = value,
    },
    Parameter {
        name: "weights.recency",
        grid: &[0.0, 0.02, 0.05, 0.1, 0.2],
        get: |s| s.weights.recency,
        set: |s, value| s.weights.recency = value,
    },
];

// Less than the default limit of 10. With as much, a long document could fill the whole result, and neither benchmark has
// documents that would show it.
const DELIVERY: [Parameter; 1] = [Parameter {
    name: "per_source",
    grid: &[1.0, 2.0, 3.0, 4.0, 6.0, 8.0],
    get: |s| s.per_source as f64,
    set: |s, value| s.per_source = value as usize,
}];

const PASSAGES: [Parameter; 1] = [Parameter {
    name: "passages.target_max",
    grid: &[450.0, 675.0, 900.0, 1350.0, 1800.0, 2700.0],
    get: |s| s.tuning.passages.target_max as f64,
    set: |s, value| s.tuning.passages = passage_sizes(value as usize),
}];

const GRAPH: [Parameter; 1] = [Parameter {
    name: "weights.graph",
    grid: &[0.0, 0.1, 0.25, 0.5, 1.0, 2.0],
    get: |s| s.weights.graph,
    set: |s, value| s.weights.graph = value,
}];

const FUSION_K: Parameter = Parameter {
    name: "rrf.k",
    grid: &[2.0, 5.0, 10.0, 20.0, 40.0, 60.0, 100.0],
    get: |s| s.rrf_k,
    set: |s, value| s.rrf_k = value,
};

const DENSE_WEIGHT: Parameter = Parameter {
    name: "weights.dense",
    grid: &[0.0, 0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0],
    get: |s| s.weights.dense,
    set: |s, value| s.weights.dense = value,
};

/// All sizes in the proportions of the initial ones, 200, 400, 900 and 1300.
fn passage_sizes(target_max: usize) -> PassageSizes {
    PassageSizes {
        tail: target_max * 2 / 9,
        target_min: target_max * 4 / 9,
        target_max,
        max: target_max * 13 / 9,
    }
}

/// What a group of parameters is judged by, always with the gates open.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// nDCG@10 of turns without vectors.
    Ranking,
    /// Share of the evidence turns within the default limit and budget.
    Delivery,
    /// Mean of the two above. A turn counts as found with any of its pieces, so the first alone would favour large
    /// pieces, which match more, and the second small ones, which cost less of the budget.
    Passages,
    /// nDCG@10 of turns with the graph channel. LongMemEval has no graph and does not change.
    Graph,
    /// Mean of nDCG@10 of turns without vectors and with those of each model, because the defaults serve all of them.
    Fusion,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Score {
    pub longmemeval: f64,
    pub locomo: f64,
    /// `recall@5` of each corpus.
    pub fixtures: [f64; 2],
}

impl Score {
    pub fn mean(&self) -> f64 {
        f64::midpoint(self.longmemeval, self.locomo)
    }

    fn is_allowed(&self, current: &Self, start: &Self) -> bool {
        self.mean() >= current.mean() + MIN_GAIN
            && self.longmemeval >= current.longmemeval - MAX_LOSS
            && self.locomo >= current.locomo - MAX_LOSS
            && (0..CORPORA.len()).all(|corpus| {
                self.fixtures[corpus] >= start.fixtures[corpus] - FIXTURE_LOSS[corpus]
            })
    }
}

#[derive(Serialize, Deserialize)]
pub struct Trial {
    pub stage: Stage,
    pub pass: usize,
    pub parameter: String,
    pub value: f64,
    pub score: Score,
    /// Whether the value replaced the current one.
    pub chosen: bool,
}

struct State {
    settings: Settings,
    score: Score,
}

/// What a gate lets through. For the fixtures, `foreign` are their own questions without an answer.
#[derive(Serialize, Deserialize)]
pub struct GatePoint {
    pub gate: f64,
    pub corpora: Vec<GateCorpus>,
}

#[derive(Serialize, Deserialize)]
pub struct GateCorpus {
    pub name: String,
    /// Share of the answerable questions with an evidence turn among the hits.
    pub found: f64,
    /// Share of the questions about other histories that return nothing.
    pub foreign_nothing: f64,
    /// Share of the benchmark's own unanswerable questions that return nothing.
    pub unanswerable_nothing: Option<f64>,
}

/// Everything about a series of gates but the gate.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Series {
    pub mode: Mode,
    pub evidence_terms: usize,
    /// Different terms a passage needs. Always 1 when asked.
    pub min_terms: usize,
    /// The gate is the similarity to the vectors of this model, with the evidence gates already chosen.
    pub model: Option<Model>,
}

#[derive(Serialize, Deserialize)]
pub struct Sweep {
    #[serde(flatten)]
    pub series: Series,
    pub points: Vec<GatePoint>,
}

#[derive(Serialize, Deserialize)]
pub struct Threshold {
    pub model: Model,
    pub mode: Mode,
    /// `None` when no threshold is better than none.
    pub similarity: Option<f64>,
}

#[derive(Serialize, Deserialize)]
pub struct Tuned {
    pub provenance: Provenance,
    pub start: Settings,
    pub trials: Vec<Trial>,
    pub sweeps: Vec<Sweep>,
    pub thresholds: Vec<Threshold>,
    pub result: Settings,
}

pub struct Tuner<'a> {
    pub longmemeval: &'a Dataset,
    pub locomo: &'a Dataset,
    pub fixtures: &'a Path,
    pub embedders: &'a [Embedder],
    pub jobs: usize,
}

/// The development instances of a dataset, stored with certain passage sizes.
struct Stores<'a> {
    dataset: &'a Dataset,
    sizes: PassageSizes,
    /// The model of the vectors, if there are any.
    model: Option<Model>,
    /// Index of the instance and its store. A file is only open while it is used.
    memories: Vec<(usize, Memory)>,
    _directory: TempDir,
}

impl<'a> Tuner<'a> {
    pub fn tune(&self, start: Settings) -> Result<Tuned> {
        let provenance = Provenance::collect()?;
        let mut stores = Vec::new();
        let mut trials = Vec::new();
        let mut best = start.clone();
        // The cap per source limits what the ranking can reach, so it comes first, and again once the ranking changed.
        let stages: [(Stage, &[Parameter]); 4] = [
            (Stage::Delivery, &DELIVERY),
            (Stage::Ranking, &RANKING),
            (Stage::Passages, &PASSAGES),
            (Stage::Delivery, &DELIVERY),
        ];
        for (stage, parameters) in stages {
            self.descend(stage, parameters, &mut best, &mut stores, &mut trials)?;
        }
        if !self.embedders.is_empty() {
            self.fuse(&mut best, &mut stores, &mut trials)?;
        }
        // What a weight does depends on `k`.
        self.descend(Stage::Graph, &GRAPH, &mut best, &mut stores, &mut trials)?;
        let (sweeps, thresholds) = self.gates(&mut best, &mut stores)?;
        Ok(Tuned {
            provenance,
            start,
            trials,
            sweeps,
            thresholds,
            result: best,
        })
    }

    /// First how many terms the evidence is relative to, by the best balance any gate reaches with it, then the gate of
    /// each mode, then the similarity for each model.
    fn gates(
        &self,
        best: &mut Settings,
        stores: &mut Vec<Stores<'a>>,
    ) -> Result<(Vec<Sweep>, Vec<Threshold>)> {
        let mut sweeps = Vec::new();
        let series = |mode, evidence_terms, min_terms| Series {
            mode,
            evidence_terms,
            min_terms,
            model: None,
        };
        let steps: Vec<f64> = (0..=20).map(|step| f64::from(step) / 20.0).collect();

        let current = best.tuning.evidence_terms;
        let mut balances = Vec::new();
        // Not more than 6, so that three rare words are enough for a pasted page, which neither benchmark has.
        for terms in 2..=6 {
            let sweep = self.sweep(series(Mode::Ask, terms, 1), &steps, best, stores)?;
            balances.push((terms, most_balanced(&sweep.points)?.balance()));
            sweeps.push(sweep);
        }
        let terms = closest(&balances, current);
        best.tuning.evidence_terms = terms;
        let asked = sweeps
            .iter()
            .find(|sweep| sweep.series.evidence_terms == terms)
            .context("no gates were tried")?;
        best.tuning.ask_gate = highest_harmless(&asked.points)?.gate;

        let mut choice: Option<(usize, f64, f64)> = None;
        for min_terms in 1..=3 {
            let sweep = self.sweep(series(Mode::Inject, terms, min_terms), &steps, best, stores)?;
            if let Some(point) = most_found_in_silence(&sweep.points)
                && choice.is_none_or(|(_, _, found)| point.found() > found)
            {
                choice = Some((min_terms, point.gate, point.found()));
            }
            sweeps.push(sweep);
        }
        let (min_terms, gate, _) = choice.context("no gate keeps injection silent enough")?;
        best.tuning.inject_min_terms = min_terms;
        best.tuning.inject_gate = gate;

        let mut thresholds = Vec::new();
        // Above 1 no vector is similar enough, which is the same as no threshold.
        let steps: Vec<f64> = (4..=21).map(|step| f64::from(step) / 20.0).collect();
        for embedder in self.embedders {
            for mode in [Mode::Ask, Mode::Inject] {
                let series = Series {
                    model: Some(embedder.model),
                    ..series(mode, terms, if mode == Mode::Ask { 1 } else { min_terms })
                };
                let sweep = self.sweep(series, &steps, best, stores)?;
                let without = sweep.points.last().context("no gates were tried")?;
                let (best, is_better) = match mode {
                    Mode::Inject => {
                        let best = most_found_in_silence(&sweep.points).unwrap_or(without);
                        (best, best.found() >= without.found() + MIN_GAIN)
                    }
                    _ => {
                        let best = most_balanced(&sweep.points)?;
                        (best, best.balance() >= without.balance() + MIN_GAIN)
                    }
                };
                thresholds.push(Threshold {
                    model: embedder.model,
                    mode,
                    similarity: is_better.then_some(best.gate),
                });
                sweeps.push(sweep);
            }
        }
        Ok((sweeps, thresholds))
    }

    fn descend(
        &self,
        stage: Stage,
        parameters: &[Parameter],
        best: &mut Settings,
        stores: &mut Vec<Stores<'a>>,
        trials: &mut Vec<Trial>,
    ) -> Result<()> {
        let mut state = State {
            settings: best.clone(),
            score: self.score(stage, best, stores)?,
        };
        let start = state.score;
        for pass in 1..=MAX_PASSES {
            let before = state.settings.clone();
            for parameter in parameters {
                let candidates = parameter
                    .candidates(&state.settings)
                    .map(|(value, steps, settings)| {
                        (parameter.name.to_owned(), value, steps, settings)
                    })
                    .collect();
                self.try_all(stage, pass, candidates, &start, &mut state, stores, trials)?;
            }
            if state.settings == before {
                break;
            }
        }
        *best = state.settings;
        Ok(())
    }

    /// `k` and the weight of the vectors depend on each other, so every pair is tried.
    fn fuse(
        &self,
        best: &mut Settings,
        stores: &mut Vec<Stores<'a>>,
        trials: &mut Vec<Trial>,
    ) -> Result<()> {
        let mut state = State {
            settings: best.clone(),
            score: self.score(Stage::Fusion, best, stores)?,
        };
        let start = state.score;
        let mut candidates = Vec::new();
        for (k, k_steps, settings) in FUSION_K.candidates(best) {
            for (weight, steps, settings) in DENSE_WEIGHT.candidates(&settings) {
                let name = format!("weights.dense with rrf.k {k}");
                candidates.push((name, weight, k_steps + steps, settings));
            }
        }
        self.try_all(
            Stage::Fusion,
            1,
            candidates,
            &start,
            &mut state,
            stores,
            trials,
        )?;
        *best = state.settings;
        Ok(())
    }

    /// Scores every candidate and moves to the best one that is allowed.
    #[expect(clippy::too_many_arguments, reason = "the state of one search")]
    fn try_all(
        &self,
        stage: Stage,
        pass: usize,
        candidates: Vec<(String, f64, usize, Settings)>,
        start: &Score,
        state: &mut State,
        stores: &mut Vec<Stores<'a>>,
        trials: &mut Vec<Trial>,
    ) -> Result<()> {
        let mut allowed: Vec<(usize, usize, State)> = Vec::new();
        for (parameter, value, steps, settings) in candidates {
            let score = if settings == state.settings {
                state.score
            } else {
                self.score(stage, &settings, stores)?
            };
            if score.is_allowed(&state.score, start) {
                allowed.push((steps, trials.len(), State { settings, score }));
            }
            trials.push(Trial {
                stage,
                pass,
                parameter,
                value,
                score,
                chosen: false,
            });
        }
        let highest = allowed
            .iter()
            .map(|(_, _, state)| state.score.mean())
            .fold(f64::NEG_INFINITY, f64::max);
        let choice = allowed
            .into_iter()
            .filter(|(_, _, state)| state.score.mean() >= highest - TIE)
            .min_by_key(|(steps, trial, _)| (*steps, *trial));
        if let Some((_, trial, chosen)) = choice {
            trials[trial].chosen = true;
            eprintln!(
                "{stage:?} pass {pass}: {} = {}, objective {:.4} -> {:.4}",
                trials[trial].parameter,
                trials[trial].value,
                state.score.mean(),
                chosen.score.mean()
            );
            *state = chosen;
        }
        Ok(())
    }

    fn score(
        &self,
        stage: Stage,
        settings: &Settings,
        stores: &mut Vec<Stores<'a>>,
    ) -> Result<Score> {
        const ORDER: (View, &str) = (View::Ranking, "turn.ndcg@10");
        const BUDGET: (View, &str) = (View::Delivered(Mode::Ask), "ask.turn.share");
        let parts: &[(Arm, (View, &str))] = match stage {
            Stage::Ranking => &[(Arm::Recency, ORDER)],
            Stage::Delivery => &[(Arm::Recency, BUDGET)],
            Stage::Passages => &[(Arm::Recency, ORDER), (Arm::Recency, BUDGET)],
            Stage::Graph => &[(Arm::Graph, ORDER)],
            Stage::Fusion => &[
                (Arm::Recency, ORDER),
                (Arm::Static, ORDER),
                (Arm::Transformer, ORDER),
            ],
        };
        let mut objective = |dataset: &'a Dataset| -> Result<f64> {
            let mut sum = 0.0;
            for &(arm, (view, metric)) in parts {
                let stores = self.stores(dataset, settings.tuning.passages, arm.model(), stores)?;
                let measured = self.measure(stores, arm, settings, |probe, question, _| {
                    if !question.answerable {
                        return Ok(Metrics::new());
                    }
                    let vector = probe.vector(&question.text)?;
                    let ranked = probe.search(question, vector.as_deref(), view, Gates::OPEN)?;
                    let mut metrics = ranking(question, &ranked);
                    metrics.extend(delivered(question, &ranked, "ask"));
                    Ok(metrics)
                })?;
                sum += measured.get(metric).copied().context("no questions")?;
            }
            Ok(sum / parts.len() as f64)
        };
        let mut fixtures = [0.0; 2];
        for (recall, corpus) in fixtures.iter_mut().zip(CORPORA) {
            let measured = fixture::measure(
                self.fixtures,
                corpus,
                settings,
                None,
                Mode::Ask,
                Gates::OPEN,
            )?;
            *recall = measured["recall@5"];
        }
        Ok(Score {
            longmemeval: objective(self.longmemeval)?,
            locomo: objective(self.locomo)?,
            fixtures,
        })
    }

    fn sweep(
        &self,
        series: Series,
        steps: &[f64],
        settings: &Settings,
        stores: &mut Vec<Stores<'a>>,
    ) -> Result<Sweep> {
        let arm = series
            .model
            .map_or(Arm::Recency, |model| Arm::of_model(model)[0]);
        let view = View::Delivered(series.mode);
        let mut points = Vec::new();
        for &gate in steps {
            let mut settings = settings.clone();
            settings.tuning.evidence_terms = series.evidence_terms;
            let mut gates = Gates::default();
            match (series.model, series.mode) {
                (Some(_), _) => gates.similarity = Some(gate),
                (None, Mode::Inject) => {
                    settings.tuning.inject_gate = gate;
                    settings.tuning.inject_min_terms = series.min_terms;
                }
                (None, _) => settings.tuning.ask_gate = gate,
            }
            let mut corpora = Vec::new();
            for dataset in [self.longmemeval, self.locomo] {
                let stores =
                    self.stores(dataset, settings.tuning.passages, series.model, stores)?;
                let measured =
                    self.measure(stores, arm, &settings, |probe, question, foreign| {
                        let mut metrics = Metrics::new();
                        let vector = probe.vector(&question.text)?;
                        let hits = probe.search(question, vector.as_deref(), view, gates)?;
                        if question.answerable {
                            metrics.extend(delivered(question, &hits, "hits"));
                        } else {
                            metrics.insert("unanswerable".to_owned(), flag(hits.is_empty()));
                        }
                        if let Some(foreign) = foreign {
                            let vector = probe.vector(&foreign.text)?;
                            let hits = probe.search(foreign, vector.as_deref(), view, gates)?;
                            metrics.insert("foreign".to_owned(), flag(hits.is_empty()));
                        }
                        Ok(metrics)
                    })?;
                let value = |name: &str| measured.get(name).copied();
                corpora.push(GateCorpus {
                    name: dataset.name.to_owned(),
                    found: value("hits.turn.any").context("no questions")?,
                    foreign_nothing: value("foreign").context("no questions")?,
                    unanswerable_nothing: value("unanswerable"),
                });
            }
            // The fixtures have no vectors here.
            if series.model.is_none() {
                for corpus in CORPORA {
                    let measured = fixture::measure(
                        self.fixtures,
                        corpus,
                        &settings,
                        None,
                        series.mode,
                        gates,
                    )?;
                    corpora.push(GateCorpus {
                        name: corpus.name.to_owned(),
                        found: measured["recall@5"],
                        foreign_nothing: measured["nothing"],
                        unanswerable_nothing: None,
                    });
                }
            }
            points.push(GatePoint { gate, corpora });
        }
        Ok(Sweep { series, points })
    }

    /// The means over the development questions, instances in parallel.
    fn measure(
        &self,
        stores: &Stores<'_>,
        arm: Arm,
        settings: &Settings,
        question: impl Fn(
            &Probe<'_>,
            &crate::data::Question,
            Option<&crate::data::Question>,
        ) -> Result<Metrics>
        + Sync,
    ) -> Result<Metrics> {
        let measured = parallel(self.jobs, &stores.memories, |(index, memory)| {
            let store = memory.reopen(&settings.tuning)?;
            let probe = Probe {
                memory,
                store: &store,
                settings,
                arm,
                embedder: self.embedder(arm.model()),
            };
            let questions = &stores.dataset.instances[*index].questions;
            let mut all = Vec::new();
            for (position, asked) in questions.iter().enumerate() {
                if Split::of(&asked.id) == Split::Development {
                    let foreign = foreign_question(stores.dataset, *index, position);
                    all.push(question(&probe, asked, foreign)?);
                }
            }
            Ok(all)
        })?;
        Ok(means(measured.iter().flatten()))
    }

    fn embedder(&self, model: Option<Model>) -> Option<&'a Embedder> {
        let model = model?;
        self.embedders
            .iter()
            .find(|embedder| embedder.model == model)
    }

    fn stores<'s>(
        &self,
        dataset: &'a Dataset,
        sizes: PassageSizes,
        model: Option<Model>,
        stores: &'s mut Vec<Stores<'a>>,
    ) -> Result<&'s Stores<'a>> {
        let known = stores.iter().position(|stores| {
            stores.dataset.name == dataset.name && stores.sizes == sizes && stores.model == model
        });
        let index = match known {
            Some(index) => index,
            None => {
                stores.push(self.build(dataset, sizes, model)?);
                stores.len() - 1
            }
        };
        Ok(&stores[index])
    }

    fn build(
        &self,
        dataset: &'a Dataset,
        sizes: PassageSizes,
        model: Option<Model>,
    ) -> Result<Stores<'a>> {
        let directory = tempfile::tempdir()?;
        let is_used = |index: &usize| {
            let questions = &dataset.instances[*index].questions;
            questions
                .iter()
                .any(|question| Split::of(&question.id) == Split::Development)
        };
        let used: Vec<usize> = (0..dataset.instances.len()).filter(is_used).collect();
        let mut tuning = memoryd::Tuning::default();
        tuning.passages = sizes;
        let memories = parallel(self.jobs, &used, |&index| {
            let path = directory.path().join(format!("{index}.db"));
            let (memory, store) = Memory::create(path, &dataset.instances[index], &tuning)?;
            if dataset.instances[index].named_speakers {
                Memory::add_graph(&store, &dataset.instances[index])?;
            }
            if let Some(embedder) = self.embedder(model) {
                embedder.embed_store(&store, |_| None)?;
            }
            Ok((index, memory))
        })?;
        Ok(Stores {
            dataset,
            sizes,
            model,
            memories,
            _directory: directory,
        })
    }
}

impl GatePoint {
    /// Mean of the questions found, over the corpora.
    pub fn found(&self) -> f64 {
        let sum: f64 = self.corpora.iter().map(|corpus| corpus.found).sum();
        sum / self.corpora.len() as f64
    }

    /// Mean of questions found and foreign questions kept out, over the corpora.
    pub fn balance(&self) -> f64 {
        let sum: f64 = self
            .corpora
            .iter()
            .map(|corpus| f64::midpoint(corpus.found, corpus.foreign_nothing))
            .sum();
        sum / self.corpora.len() as f64
    }
}

/// Of the gates that keep [`INJECT_SILENCE`] on every corpus the one that finds most, of equal ones the lowest.
fn most_found_in_silence(points: &[GatePoint]) -> Option<&GatePoint> {
    points
        .iter()
        .filter(|point| {
            let mut corpora = point.corpora.iter();
            corpora.all(|corpus| corpus.foreign_nothing >= INJECT_SILENCE)
        })
        .reduce(|best, point| {
            if point.found() > best.found() {
                point
            } else {
                best
            }
        })
}

/// The current value, unless another one has a balance better by [`MIN_GAIN`]; then the closest of those within [`TIE`] of
/// the best.
fn closest(balances: &[(usize, f64)], current: usize) -> usize {
    let highest = balances
        .iter()
        .map(|(_, balance)| *balance)
        .fold(0.0, f64::max);
    let is_close = |(value, balance): &&(usize, f64)| {
        let margin = if *value == current { MIN_GAIN } else { TIE };
        *balance >= highest - margin
    };
    balances
        .iter()
        .filter(is_close)
        .min_by_key(|(value, _)| value.abs_diff(current))
        .map_or(current, |(value, _)| *value)
}

/// The highest gate that costs at most [`ASK_LOSS`] of the questions found on every corpus.
fn highest_harmless(points: &[GatePoint]) -> Result<&GatePoint> {
    let open = points.first().context("no gates were tried")?;
    points
        .iter()
        .take_while(|point| {
            let mut pairs = point.corpora.iter().zip(&open.corpora);
            pairs.all(|(here, open)| here.found >= open.found - ASK_LOSS)
        })
        .last()
        .context("no gates were tried")
}

/// The gate with the best balance, of equal ones the lowest.
fn most_balanced(points: &[GatePoint]) -> Result<&GatePoint> {
    points
        .iter()
        .reduce(|best, point| {
            if point.balance() > best.balance() {
                point
            } else {
                best
            }
        })
        .context("no gates were tried")
}

/// Applies a function to every item on several threads and keeps the order.
fn parallel<T: Sync, R: Send>(
    jobs: usize,
    items: &[T],
    apply: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            scope.spawn(|| {
                while let Some((index, item)) = {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    items.get(index).map(|item| (index, item))
                } {
                    let result = apply(item);
                    if let Ok(mut results) = results.lock() {
                        results.push((index, result));
                    }
                }
            });
        }
    });
    let mut results = results
        .into_inner()
        .map_err(|_| anyhow!("a worker thread panicked"))?;
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(gate: f64, found: f64, foreign_nothing: f64) -> GatePoint {
        GatePoint {
            gate,
            corpora: vec![GateCorpus {
                name: "x".to_owned(),
                found,
                foreign_nothing,
                unanswerable_nothing: None,
            }],
        }
    }

    #[test]
    fn gates_follow_their_rules() {
        let points = [
            point(0.0, 0.900, 0.0),
            point(0.1, 0.895, 0.1),
            point(0.2, 0.880, 0.3),
            point(0.3, 0.700, 0.9),
            point(0.4, 0.300, 1.0),
        ];
        assert_eq!(highest_harmless(&points).unwrap().gate, 0.1);
        assert_eq!(most_balanced(&points).unwrap().gate, 0.3);
        assert_eq!(most_found_in_silence(&points).unwrap().gate, 0.4);
        assert!(most_found_in_silence(&points[..4]).is_none());
    }

    #[test]
    fn a_value_moves_no_further_than_it_has_to() {
        // 3 is as good as 5 within the tie; 2 would only be good enough for the current value.
        let balances = [(2, 0.7985), (3, 0.7995), (5, 0.8)];
        assert_eq!(closest(&balances, 1), 3);
        assert_eq!(closest(&balances, 2), 2);
    }

    #[test]
    fn the_grid_contains_the_initial_values() {
        let settings = Settings::default();
        for parameter in RANKING
            .iter()
            .chain(&DELIVERY)
            .chain(&PASSAGES)
            .chain(&GRAPH)
            .chain([&FUSION_K, &DENSE_WEIGHT])
        {
            let mut same = settings.clone();
            (parameter.set)(&mut same, (parameter.get)(&settings));
            assert_eq!(same, settings, "{}", parameter.name);
            assert!(parameter.grid.contains(&(parameter.get)(&settings)));
        }
    }

    #[test]
    fn parallel_work_keeps_its_order() {
        let items: Vec<usize> = (0..100).collect();
        let doubled = parallel(8, &items, |item| Ok(item * 2)).unwrap();
        assert!(
            doubled
                .iter()
                .zip(&items)
                .all(|(double, item)| *double == item * 2)
        );
        assert!(parallel(2, &items, |item| Err::<(), _>(anyhow!("{item}"))).is_err());
    }
}
