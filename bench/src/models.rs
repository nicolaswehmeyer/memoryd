//! What the models of `memoryd-models`, and others in the same format, find: on the notes in several languages and on
//! the benchmarks. Also finds the similarity from which a vector alone is enough.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use memoryd::{Channels, Embedder, Mode, ModelError, Query, Store};
use memoryd_models::{LocalEmbedder, Model, ModelFolder, Pooling, Recipe, Settings as Threads};

use crate::data::Dataset;
use crate::memory::{Memory, Settings};
use crate::metrics::{Metrics, RANKING_DEPTH, Ranked, delivered, flag, means, percentile, ranking};
use crate::multilingual::{self, Corpus, Part};
use crate::run::foreign_question;

/// A model and the vectors it has made, because the histories of a benchmark share most of their text.
struct Remembered {
    embedder: LocalEmbedder,
    known: Mutex<HashMap<String, Vec<f32>>>,
}

impl Remembered {
    fn all(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        let mut known = self.known.lock().map_err(|_| "a thread failed")?;
        let mut new: Vec<String> = texts
            .iter()
            .filter(|text| !known.contains_key(*text))
            .cloned()
            .collect();
        new.sort();
        new.dedup();
        let vectors = self.embedder.embed_passages(&new)?;
        known.extend(new.into_iter().zip(vectors));
        Ok(texts.iter().map(|text| known[text].clone()).collect())
    }
}

impl Embedder for Remembered {
    fn model(&self) -> &str {
        &self.embedder.recipe().id
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.all(texts)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        Ok(self.embedder.embed_query(text)?)
    }
}

/// `english`, `multilingual` or another model by its name, or a folder with a model that wants nothing in front of a text and takes the mean of its
/// tokens.
pub fn load(name: &str, folder: Option<PathBuf>) -> Result<LocalEmbedder> {
    let threads = Threads::dedicated();
    if let Some(model) = Model::from_name(name) {
        let folder = match folder {
            Some(folder) => ModelFolder::new(folder),
            None => ModelFolder::of_user()?,
        };
        return Ok(LocalEmbedder::new(&folder, model, threads)?);
    }
    let mut recipe = Recipe::new("own", Pooling::Mean);
    recipe.id = name.to_owned().into();
    anyhow::ensure!(
        Path::new(name).join("model.onnx").exists(),
        "{name} is no model and no folder with one"
    );
    Ok(LocalEmbedder::from_files(name, recipe, threads))
}

pub fn run(
    embedder: LocalEmbedder,
    fixtures: &Path,
    datasets: &[Dataset],
    min_similarity: Option<f64>,
) -> Result<()> {
    let known = embedder.recipe().min_similarity;
    let embedder = Remembered {
        embedder,
        known: Mutex::default(),
    };
    let settings = Settings::default();
    let threshold = min_similarity.or(known);
    for language in multilingual::LANGUAGES {
        let corpus = Corpus::load(fixtures, language, &settings)?;
        corpus.embed(&embedder, threshold)?;
        let mut foreign = corpus.unanswerable_similarities(&embedder)?;
        foreign.sort_by(f64::total_cmp);
        println!(
            "\n{} (unanswerable questions: 95% below {:.3}, highest {:.3})\n\n{}",
            language.code(),
            percentile(&foreign, 0.95),
            percentile(&foreign, 1.0),
            multilingual::HEADER
        );
        let measured = corpus.measure_with(&settings, Part::All, None, Some(&embedder))?;
        println!("{}", multilingual::line("words and vectors", &measured));
    }
    for dataset in datasets {
        benchmark(&embedder, dataset, &settings, threshold)?;
    }
    Ok(())
}

fn benchmark(
    embedder: &Remembered,
    dataset: &Dataset,
    settings: &Settings,
    threshold: Option<f64>,
) -> Result<()> {
    let (mut all, mut foreign) = (Vec::new(), Vec::new());
    for (index, instance) in dataset.instances.iter().enumerate() {
        let directory = tempfile::tempdir()?;
        let (memory, store) = Memory::create(
            directory.path().join("memory.db"),
            instance,
            &settings.tuning,
        )?;
        store.embed_pending(embedder)?;
        store.set_min_similarity(threshold)?;
        for (position, question) in instance.questions.iter().enumerate() {
            let mut metrics = Metrics::new();
            if let Some(other) = foreign_question(dataset, index, position) {
                let vector = embed(embedder, &other.text)?;
                foreign.extend(nearest(&store, &vector)?);
                let query = Query::new(other.text.as_str())
                    .vector(vector)
                    .mode(Mode::Inject);
                metrics.insert(
                    "inject.foreign.nothing".to_owned(),
                    flag(store.search(query)?.is_empty()),
                );
            }
            if is_answerable(&question.kind) {
                let query = Query::new(question.text.as_str())
                    .vector(embed(embedder, &question.text)?)
                    .now(question.time);
                let ranked = |query: Query| -> Result<Vec<Ranked>> {
                    let hits = store.search(query)?;
                    Ok(hits
                        .iter()
                        .map(|hit| Ranked {
                            turn: memory.turn(&hit.reference),
                            chars: hit.text.chars().count(),
                        })
                        .collect())
                };
                metrics.extend(ranking(
                    question,
                    &ranked(query.clone().limit(RANKING_DEPTH).no_budget())?,
                ));
                metrics.extend(delivered(question, &ranked(query.clone())?, "ask"));
                metrics.extend(delivered(
                    question,
                    &ranked(query.mode(Mode::Inject))?,
                    "inject",
                ));
            }
            all.push(metrics);
        }
    }
    foreign.sort_by(f64::total_cmp);
    let means = means(&all);
    let of = |name: &str| means.get(name).copied().unwrap_or(f64::NAN);
    println!(
        "\n### {} (questions about something else: 95% below {:.3})\n",
        dataset.name,
        percentile(&foreign, 0.95)
    );
    println!(
        "| sessions all@5 | turns share@10 | turns nDCG@10 | share in 4000 characters | injected any | foreign silent |\n|---:|---:|---:|---:|---:|---:|"
    );
    println!(
        "| {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
        of("session.all@5"),
        of("turn.share@10"),
        of("turn.ndcg@10"),
        of("ask.turn.share"),
        of("inject.turn.any"),
        of("inject.foreign.nothing")
    );
    Ok(())
}

fn is_answerable(kind: &str) -> bool {
    ![crate::data::UNANSWERABLE, crate::locomo::ADVERSARIAL].contains(&kind)
}

fn embed(embedder: &Remembered, text: &str) -> Result<Vec<f32>> {
    embedder
        .embed_query(text)
        .map_err(|error| anyhow::anyhow!(error))
        .context("embedding a question")
}

/// The highest similarity of anything in the store.
pub fn nearest(store: &Store, vector: &[f32]) -> Result<Option<f64>> {
    let channels = Channels {
        dense: true,
        ..Channels::NONE
    };
    let query = Query {
        channels,
        ..Query::new("").vector(vector.to_vec()).limit(1)
    };
    Ok(store
        .search(query)?
        .first()
        .and_then(|hit| hit.scores.similarity))
}
