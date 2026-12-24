//! The synthetic corpora of the repository, the only ones here with documents, titles and headings.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use memoryd::{Conversation, Document, Mode, Options, Query, Store, Turn};
use serde::Deserialize;

use crate::memory::{Gates, Settings};
use crate::metrics::{Metrics, flag, means};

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

/// Measures recall among the first five hits (`recall@5`) of the questions the corpus answers and how often a search for
/// one of the others returns nothing (`nothing`).
pub fn measure(
    root: &Path,
    corpus: Corpus,
    settings: &Settings,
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
    let mut measured = Vec::new();
    for line in fs::read_to_string(root.join("questions.jsonl"))?.lines() {
        let question: Question = serde_json::from_str(line)?;
        let hits = store.search(&Query {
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
            let found = hits
                .iter()
                .flat_map(|hit| std::iter::once(&hit.reference).chain(&hit.merged))
                .any(|reference| question.gold.contains(&reference.to_string()));
            metrics.insert("recall@5".to_owned(), flag(found));
        }
        measured.push(metrics);
    }
    Ok(means(&measured))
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
