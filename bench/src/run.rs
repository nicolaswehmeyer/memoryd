//! Runs every arm on every question and writes the measurements.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use memoryd::{Mode, Store};
use serde::{Deserialize, Serialize};

use crate::arm::Arm;
use crate::baseline::Baseline;
use crate::data::{Dataset, Instance, Question, Split};
use crate::embed::{Embedder, EmbeddingSpeed, Reranker};
use crate::memory::{Gates, Memory, Search, Settings, View};
use crate::metrics::{
    Metrics, RANKING_DEPTH, Ranked, delivered, flag, means, paired_difference, percentile, ranking,
};
use crate::provenance::Provenance;

/// Row over all questions the benchmark counts as answerable.
pub const ANSWERABLE: &str = "all answerable";
/// Configuration name of the baseline, which has no settings.
pub const FIXED: &str = "fixed";
/// The defaults of the library, or the settings the run was given.
pub const CURRENT: &str = "current";
pub const UNTUNED: &str = "untuned";

/// What the speed of the models is measured with. Longer texts are cut, as they are when they are stored.
const PROBE_PASSAGES: usize = 1000;
const PROBE_CHARS: usize = 900;
const PROBE_QUESTIONS: usize = 200;

/// Metrics compared between arms.
const COMPARED: [&str; 4] = [
    "session.all@5",
    "turn.share@10",
    "turn.ndcg@10",
    "ask.turn.share",
];

#[derive(Serialize)]
struct Row<'a> {
    dataset: &'a str,
    settings: &'a str,
    arm: Arm,
    question: &'a str,
    kind: &'a str,
    split: Split,
    metrics: Metrics,
}

#[derive(Serialize, Deserialize)]
pub struct Summary {
    pub provenance: Provenance,
    /// What the arms ran with, by name.
    pub settings: BTreeMap<String, Settings>,
    pub models: Vec<ModelSummary>,
    pub datasets: Vec<DatasetSummary>,
}

#[derive(Serialize, Deserialize)]
pub struct ModelSummary {
    pub name: String,
    pub speed: EmbeddingSpeed,
}

#[derive(Serialize, Deserialize)]
pub struct DatasetSummary {
    pub name: String,
    pub instances: usize,
    pub sessions: usize,
    pub turns: usize,
    pub unresolved_evidence: usize,
    pub results: Vec<ArmSummary>,
    pub differences: Vec<Difference>,
}

#[derive(Serialize, Deserialize)]
pub struct ArmSummary {
    pub settings: String,
    pub arm: Arm,
    /// Milliseconds to store one instance: text, and the facts or vectors the arm needs. Without the time to compute the
    /// vectors.
    pub ingest_ms_p50: f64,
    pub query_ms_p50: f64,
    pub query_ms_p95: f64,
    pub groups: Vec<Group>,
}

#[derive(Serialize, Deserialize)]
pub struct Group {
    pub split: Split,
    pub kind: String,
    pub questions: usize,
    pub means: Metrics,
}

/// Paired difference on the answerable questions of the test half.
#[derive(Serialize, Deserialize)]
pub struct Difference {
    pub metric: String,
    pub of: (String, Arm),
    pub to: (String, Arm),
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

#[derive(Default)]
struct Timings {
    ingest: Vec<f64>,
    query: Vec<f64>,
}

pub struct Run<'a> {
    pub datasets: &'a [Dataset],
    pub settings: BTreeMap<String, Settings>,
    pub embedders: &'a [Embedder],
    pub reranker: Option<&'a Reranker>,
    pub output: &'a Path,
}

impl Run<'_> {
    /// Returns the folder with the results. One instance at a time, so that the timings are not disturbed.
    pub fn execute(self) -> Result<PathBuf> {
        let provenance = Provenance::collect()?;
        let folder = self.output.join(provenance.folder());
        fs::create_dir_all(&folder)?;
        let mut writer = BufWriter::new(fs::File::create(folder.join("questions.jsonl"))?);
        let models = self.models()?;
        let mut datasets = Vec::new();
        for dataset in self.datasets {
            datasets.push(self.dataset(dataset, &mut writer)?);
        }
        writer.flush()?;
        let summary = Summary {
            provenance,
            settings: self.settings,
            models,
            datasets,
        };
        write_json(&folder.join("summary.json"), &summary)?;
        Ok(folder)
    }

    /// Measures the models on passages and questions of the benchmarks.
    fn models(&self) -> Result<Vec<ModelSummary>> {
        let instances = || self.datasets.iter().flat_map(|dataset| &dataset.instances);
        let passages: Vec<String> = instances()
            .flat_map(|instance| &instance.sessions)
            .flat_map(|session| &session.turns)
            .map(|turn| turn.text.chars().take(PROBE_CHARS).collect())
            .take(PROBE_PASSAGES)
            .collect();
        let questions: Vec<String> = instances()
            .flat_map(|instance| &instance.questions)
            .map(|question| question.text.clone())
            .take(PROBE_QUESTIONS)
            .collect();
        self.embedders
            .iter()
            .map(|embedder| {
                let model = embedder.model;
                Ok(ModelSummary {
                    name: model.name().to_owned(),
                    speed: embedder.speed(&passages, &questions)?,
                })
            })
            .collect()
    }

    fn dataset(&self, dataset: &Dataset, writer: &mut impl Write) -> Result<DatasetSummary> {
        let mut rows = Vec::new();
        let mut timings: BTreeMap<(&str, Arm), Timings> = BTreeMap::new();
        for (index, instance) in dataset.instances.iter().enumerate() {
            if index % 50 == 0 {
                eprintln!("{} {index}/{}", dataset.name, dataset.instances.len());
            }
            self.baseline(dataset, instance, &mut rows, &mut timings)?;
            for (name, settings) in &self.settings {
                self.memoryd(dataset, index, (name, settings), &mut rows, &mut timings)?;
            }
        }
        for row in &rows {
            serde_json::to_writer(&mut *writer, row)?;
            writeln!(writer)?;
        }
        let sessions = dataset
            .instances
            .iter()
            .flat_map(|instance| &instance.sessions);
        Ok(DatasetSummary {
            name: dataset.name.to_owned(),
            instances: dataset.instances.len(),
            sessions: sessions.clone().count(),
            turns: sessions.map(|session| session.turns.len()).sum(),
            unresolved_evidence: dataset.unresolved_evidence,
            results: timings
                .into_iter()
                .map(|((settings, arm), timing)| summarize(settings, arm, timing, &rows))
                .collect(),
            differences: self.differences(&rows),
        })
    }

    fn baseline<'a>(
        &self,
        dataset: &'a Dataset,
        instance: &'a Instance,
        rows: &mut Vec<Row<'a>>,
        timings: &mut BTreeMap<(&'a str, Arm), Timings>,
    ) -> Result<()> {
        let directory = tempfile::tempdir()?;
        let timing = timings.entry((FIXED, Arm::Baseline)).or_default();
        let start = Instant::now();
        let mut baseline = Baseline::open(&directory.path().join("log.db"))?;
        baseline.add_instance(instance)?;
        timing.ingest.push(milliseconds(start));
        let defaults = memoryd::Query::default();
        for question in &instance.questions {
            let ranked = baseline.search(&question.text, RANKING_DEPTH, None)?;
            let mut metrics = ranking(question, &ranked);
            let start = Instant::now();
            let hits = baseline.search(
                &question.text,
                memoryd::Query::DEFAULT_LIMIT,
                defaults.budget,
            )?;
            timing.query.push(milliseconds(start));
            metrics.extend(delivered(question, &hits, "ask"));
            rows.push(row(dataset, FIXED, Arm::Baseline, question, metrics));
        }
        Ok(())
    }

    fn memoryd<'a>(
        &'a self,
        dataset: &'a Dataset,
        index: usize,
        (name, settings): (&'a str, &'a Settings),
        rows: &mut Vec<Row<'a>>,
        timings: &mut BTreeMap<(&'a str, Arm), Timings>,
    ) -> Result<()> {
        let instance = &dataset.instances[index];
        let directory = tempfile::tempdir()?;
        let start = Instant::now();
        let path = directory.path().join("memory.db");
        let (memory, store) = Memory::create(path, instance, &settings.tuning)?;
        let text = milliseconds(start);
        let mut measure = |arm: Arm, extra: f64, embedder: Option<&Embedder>| -> Result<()> {
            let timing = timings.entry((name, arm)).or_default();
            timing.ingest.push(text + extra);
            let probe = Probe {
                memory: &memory,
                store: &store,
                settings,
                arm,
                embedder,
                reranker: self.reranker,
            };
            for (position, question) in instance.questions.iter().enumerate() {
                let foreign = foreign_question(dataset, index, position);
                let (metrics, elapsed) = probe.measure(question, foreign)?;
                timing.query.push(elapsed);
                rows.push(row(dataset, name, arm, question, metrics));
            }
            Ok(())
        };
        measure(Arm::Lexical, 0.0, None)?;
        measure(Arm::Recency, 0.0, None)?;
        measure(Arm::Words, 0.0, None)?;
        if instance.named_speakers {
            let start = Instant::now();
            Memory::add_graph(&store, instance)?;
            measure(Arm::Graph, milliseconds(start), None)?;
        }
        for embedder in self.embedders {
            // A store has the vectors of one model at a time.
            store.clear_vectors()?;
            let storing = embedder.embed_store(&store)?;
            for &arm in Arm::of_model(embedder.model) {
                if arm == Arm::BgeReranked && self.reranker.is_none() {
                    continue;
                }
                measure(arm, storing, Some(embedder))?;
            }
        }
        Ok(())
    }

    /// Every arm against the baseline and against lexical search, and the current settings against the untuned ones.
    fn differences(&self, rows: &[Row<'_>]) -> Vec<Difference> {
        let mut systems: Vec<(&str, Arm)> =
            rows.iter().map(|row| (row.settings, row.arm)).collect();
        systems.sort_unstable();
        systems.dedup();
        let mut pairs = Vec::new();
        for &(settings, arm) in &systems {
            if settings != CURRENT {
                continue;
            }
            pairs.push(((CURRENT, arm), (FIXED, Arm::Baseline)));
            if !matches!(arm, Arm::Lexical | Arm::Recency | Arm::Words) {
                pairs.push(((CURRENT, arm), (CURRENT, Arm::Words)));
            }
            if systems.contains(&(UNTUNED, arm)) {
                pairs.push(((CURRENT, arm), (UNTUNED, arm)));
            }
        }
        let mut differences = Vec::new();
        for (of, to) in pairs {
            for metric in COMPARED {
                let values = |system: (&str, Arm)| -> BTreeMap<&str, f64> {
                    rows.iter()
                        .filter(|row| {
                            (row.settings, row.arm) == system
                                && row.split == Split::Test
                                && is_answerable(row)
                        })
                        .filter_map(|row| Some((row.question, *row.metrics.get(metric)?)))
                        .collect()
                };
                let (left, right) = (values(of), values(to));
                let paired: Vec<f64> = left
                    .iter()
                    .filter_map(|(question, value)| Some(value - right.get(question)?))
                    .collect();
                let [mean, low, high] = paired_difference(&paired);
                differences.push(Difference {
                    metric: metric.to_owned(),
                    of: (of.0.to_owned(), of.1),
                    to: (to.0.to_owned(), to.1),
                    mean,
                    low,
                    high,
                });
            }
        }
        differences
    }
}

/// One arm on one store.
pub struct Probe<'a> {
    pub memory: &'a Memory,
    pub store: &'a Store,
    pub settings: &'a Settings,
    pub arm: Arm,
    pub embedder: Option<&'a Embedder>,
    pub reranker: Option<&'a Reranker>,
}

impl Probe<'_> {
    /// The metrics of a question, and the milliseconds of the search as an application would run it. The time to embed
    /// the question is not part of it. The deep search before it has filled the caches.
    fn measure(&self, question: &Question, foreign: Option<&Question>) -> Result<(Metrics, f64)> {
        let vector = self.vector(&question.text)?;
        let vector = vector.as_deref();
        let ranked = self.search(question, vector, View::Ranking, self.gates())?;
        let mut metrics = ranking(question, &ranked);
        let start = Instant::now();
        let asked = self.search(question, vector, View::Delivered(Mode::Ask), self.gates())?;
        let elapsed = milliseconds(start);
        metrics.extend(delivered(question, &asked, "ask"));
        let view = View::Delivered(Mode::Inject);
        let injected = self.search(question, vector, view, self.gates())?;
        metrics.extend(delivered(question, &injected, "inject"));
        if let Some(foreign) = foreign {
            let vector = self.vector(&foreign.text)?;
            for (mode, name) in [(Mode::Ask, "ask"), (Mode::Inject, "inject")] {
                let view = View::Delivered(mode);
                let hits = self.search(foreign, vector.as_deref(), view, self.gates())?;
                metrics.insert(format!("{name}.foreign.nothing"), flag(hits.is_empty()));
            }
        }
        Ok((metrics, elapsed))
    }

    /// The vector of a question, for an arm that uses one.
    pub fn vector(&self, text: &str) -> Result<Option<Vec<f32>>> {
        self.embedder
            .map(|embedder| embedder.embed(text))
            .transpose()
    }

    /// The gates of the settings, unless vectors must not find anything by themselves.
    fn gates(&self) -> Gates {
        // No similarity is above 1.
        let similarity = (self.arm == Arm::BgeOrder).then_some(2.0);
        Gates {
            evidence: None,
            similarity,
        }
    }

    pub fn search(
        &self,
        question: &Question,
        vector: Option<&[f32]>,
        view: View,
        gates: Gates,
    ) -> Result<Vec<Ranked>> {
        let channels = self
            .arm
            .channels()
            .context("the baseline is no memoryd arm")?;
        let settings = (self.arm == Arm::BgeRrf).then(|| Settings {
            rrf_k: Some(memoryd::Fusion::DEFAULT_K),
            ..self.settings.clone()
        });
        self.memory.search(
            self.store,
            &Search {
                text: &question.text,
                vector,
                now: question.time,
                channels,
                settings: settings.as_ref().unwrap_or(self.settings),
                gates,
                reranker: self.reranker.filter(|_| self.arm == Arm::BgeReranked),
                view,
            },
        )
    }
}

/// A question about another history: something this store knows nothing about. It is from the same half, so that nothing
/// of the test half takes part in tuning.
pub fn foreign_question(dataset: &Dataset, instance: usize, position: usize) -> Option<&Question> {
    let split = Split::of(&dataset.instances[instance].questions[position].id);
    let count = dataset.instances.len();
    (1..count)
        .map(|distance| &dataset.instances[(instance + distance) % count].questions)
        .find_map(|questions| {
            let same_half: Vec<_> = questions
                .iter()
                .filter(|question| Split::of(&question.id) == split)
                .collect();
            let choice = position.checked_rem(same_half.len())?;
            Some(same_half[choice])
        })
}

fn row<'a>(
    dataset: &'a Dataset,
    settings: &'a str,
    arm: Arm,
    question: &'a Question,
    metrics: Metrics,
) -> Row<'a> {
    Row {
        dataset: dataset.name,
        settings,
        arm,
        question: &question.id,
        kind: &question.kind,
        split: Split::of(&question.id),
        metrics,
    }
}

fn is_answerable(row: &Row<'_>) -> bool {
    ![crate::data::UNANSWERABLE, crate::locomo::ADVERSARIAL].contains(&row.kind)
}

fn summarize(settings: &str, arm: Arm, mut timing: Timings, rows: &[Row<'_>]) -> ArmSummary {
    let mut groups: BTreeMap<(Split, String), Vec<&Metrics>> = BTreeMap::new();
    for row in rows {
        if (row.settings, row.arm) != (settings, arm) {
            continue;
        }
        let mut add = |kind: &str| {
            let group = groups.entry((row.split, kind.to_owned())).or_default();
            group.push(&row.metrics);
        };
        add(row.kind);
        if is_answerable(row) {
            add(ANSWERABLE);
        }
    }
    timing.ingest.sort_by(f64::total_cmp);
    timing.query.sort_by(f64::total_cmp);
    ArmSummary {
        settings: settings.to_owned(),
        arm,
        ingest_ms_p50: percentile(&timing.ingest, 0.5),
        query_ms_p50: percentile(&timing.query, 0.5),
        query_ms_p95: percentile(&timing.query, 0.95),
        groups: groups
            .into_iter()
            .map(|((split, kind), metrics)| Group {
                split,
                kind,
                questions: metrics.len(),
                means: means(metrics)
                    .into_iter()
                    .map(|(name, mean)| (name, rounded(mean)))
                    .collect(),
            })
            .collect(),
    }
}

/// To six decimals, more than any table shows, so that the file stays small enough for the repository.
fn rounded(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

pub fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut text = serde_json::to_string(value)?;
    text.push('\n');
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{locomo, longmemeval};

    #[test]
    fn a_run_on_the_samples_writes_a_complete_summary() {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples");
        let datasets = [
            longmemeval::load(&samples.join("longmemeval.json")).unwrap(),
            locomo::load(&samples.join("locomo.json")).unwrap(),
        ];
        let output = tempfile::tempdir().unwrap();
        let settings = BTreeMap::from([
            (CURRENT.to_owned(), Settings::default()),
            (UNTUNED.to_owned(), Settings::default()),
        ]);
        let run = Run {
            datasets: &datasets,
            settings,
            embedders: &[],
            reranker: None,
            output: output.path(),
        };
        let folder = run.execute().unwrap();
        let text = fs::read_to_string(folder.join("summary.json")).unwrap();
        let summary: Summary = serde_json::from_str(&text).unwrap();
        let arms = |index: usize| summary.datasets[index].results.len();
        assert_eq!((arms(0), arms(1)), (7, 9));
        let questions = fs::read_to_string(folder.join("questions.jsonl")).unwrap();
        // Two questions per dataset, for each arm once.
        assert_eq!(questions.lines().count(), 2 * 7 + 2 * 9);
        let same = |difference: &Difference| difference.to.0 != UNTUNED || difference.mean == 0.0;
        assert!(summary.datasets[1].differences.iter().all(same));
        assert!(!crate::report::tables(&summary).is_empty());
    }
}
