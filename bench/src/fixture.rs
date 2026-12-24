//! The synthetic corpora of the repository, the only ones here with documents, titles and headings.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use memoryd::{Conversation, Document, Mode, Options, Query, Store, Turn};
use serde::{Deserialize, Serialize};

use crate::embed::{Embedder, Model};
use crate::memory::{Gates, Settings};
use crate::metrics::{Metrics, flag, means};
use crate::provenance::Provenance;

#[derive(Clone, Copy)]
pub struct Corpus {
    pub name: &'static str,
    /// Folder below `tests/fixtures`.
    folder: &'static str,
    collections: &'static [&'static str],
}

/// Notes and conversations of similar length, and long notes among short turns.
pub const CORPORA: [Corpus; 2] = [
    Corpus {
        name: "fixture",
        folder: "",
        collections: &["home", "work"],
    },
    Corpus {
        name: "fixture, mixed",
        folder: "mixed",
        collections: &[""],
    },
];

#[derive(Deserialize)]
struct Question {
    question: String,
    gold: Vec<String>,
}

/// Measures recall among the first five hits (`recall@5`) and in first place (`first`) of the questions the corpus answers,
/// the same for those answered by a document (`documents.`), and how often a search for one of the others returns nothing
/// (`nothing`).
pub fn measure(
    root: &Path,
    corpus: Corpus,
    settings: &Settings,
    embedder: Option<&Embedder>,
    mode: Mode,
    gates: Gates,
) -> Result<Metrics> {
    let root = root.join(corpus.folder);
    let directory = tempfile::tempdir()?;
    let options = Options::default().tuning(settings.tuning.clone());
    let store = Store::open(directory.path().join("fixture.db"), options)?;
    for collection in corpus.collections {
        fill(&store, &root, collection)?;
    }
    if let Some(embedder) = embedder {
        embedder.embed_store(&store, |_| None)?;
    }
    let mut measured = Vec::new();
    for line in fs::read_to_string(root.join("questions.jsonl"))?.lines() {
        let question: Question = serde_json::from_str(line)?;
        let vector = embedder
            .map(|embedder| embedder.embed(&question.question))
            .transpose()?;
        let hits = store.search(&Query {
            vector,
            mode,
            limit: 5,
            budget: 10_000,
            per_source: settings.per_source,
            fusion: settings.fusion(),
            min_evidence: gates.evidence,
            min_similarity: gates.similarity,
            ..Query::new(question.question)
        })?;
        let mut metrics = Metrics::new();
        if question.gold.is_empty() {
            metrics.insert("nothing".to_owned(), flag(hits.is_empty()));
        } else {
            let place = hits.iter().position(|hit| {
                std::iter::once(&hit.reference)
                    .chain(&hit.merged)
                    .any(|reference| question.gold.contains(&reference.to_string()))
            });
            let is_document = question.gold.iter().any(|gold| gold.starts_with("doc:"));
            for prefix in ["", "documents."].iter().take(1 + usize::from(is_document)) {
                metrics.insert(format!("{prefix}recall@5"), flag(place.is_some()));
                metrics.insert(format!("{prefix}first"), flag(place == Some(0)));
            }
        }
        measured.push(metrics);
    }
    Ok(means(&measured))
}

#[derive(Serialize, Deserialize)]
pub struct Comparison {
    pub provenance: Provenance,
    pub rows: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
pub struct Row {
    pub corpus: String,
    pub settings: String,
    pub vectors: Option<Model>,
    pub ask: Metrics,
    pub inject: Metrics,
}

/// The old defaults, the new ones, and the new ones with single constants set back.
pub fn compare(
    root: &Path,
    old: &Settings,
    new: &Settings,
    embedders: &[Embedder],
) -> Result<Comparison> {
    let mut back = [new.clone(), new.clone(), new.clone(), new.clone()];
    back[0].per_source = old.per_source;
    back[1].rrf_k = old.rrf_k;
    back[2].weights.dense = old.weights.dense;
    back[3].rrf_k = old.rrf_k;
    back[3].weights.dense = old.weights.dense;
    let variants = [
        ("untuned".to_owned(), old),
        ("current".to_owned(), new),
        (format!("current, per_source {}", old.per_source), &back[0]),
        (format!("current, k {}", old.rrf_k), &back[1]),
        (format!("current, dense {}", old.weights.dense), &back[2]),
        (
            format!("current, k {}, dense {}", old.rrf_k, old.weights.dense),
            &back[3],
        ),
    ];
    let mut rows = Vec::new();
    for corpus in CORPORA {
        for embedder in std::iter::once(None).chain(embedders.iter().map(Some)) {
            for (name, settings) in &variants {
                let measure =
                    |mode| measure(root, corpus, settings, embedder, mode, Gates::default());
                rows.push(Row {
                    corpus: corpus.name.to_owned(),
                    settings: name.clone(),
                    vectors: embedder.map(|embedder| embedder.model),
                    ask: measure(Mode::Ask)?,
                    inject: measure(Mode::Inject)?,
                });
            }
        }
    }
    Ok(Comparison {
        provenance: Provenance::collect()?,
        rows,
    })
}

fn fill(store: &Store, root: &Path, collection: &str) -> Result<()> {
    for (id, path) in files(root, "notes", collection)? {
        let text = fs::read_to_string(path)?;
        let title = text.lines().next().and_then(|line| line.strip_prefix("# "));
        store.put_document(&Document {
            title: title.map(str::to_owned),
            ..Document::new(id, text.as_str())
        })?;
    }
    for (id, path) in files(root, "conversations", collection)? {
        let turns: Vec<Turn> = fs::read_to_string(path)?
            .lines()
            .map(serde_json::from_str)
            .collect::<serde_json::Result<_>>()?;
        store.put_turns(Conversation::from(id), &turns)?;
    }
    Ok(())
}

/// The files of a folder in a fixed order with their ids: the name, behind the collection if there is one.
fn files(root: &Path, kind: &str, collection: &str) -> Result<Vec<(String, PathBuf)>> {
    let folder = root.join(kind).join(collection);
    let mut paths = fs::read_dir(&folder)
        .with_context(|| format!("reading {}", folder.display()))?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    paths.sort();
    let id = |path: &PathBuf| {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if collection.is_empty() {
            name.into_owned()
        } else {
            format!("{collection}/{name}")
        }
    };
    Ok(paths.into_iter().map(|path| (id(&path), path)).collect())
}
