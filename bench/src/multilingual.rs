//! The invented notes in German, Spanish and French in `tests/fixtures/multilingual`: what a question finds by words, with
//! hints, and with vectors, when somebody asked and when nobody did.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use memoryd::{
    Conversation, Document, Embedder, Filter, Hint, Hit, Language, Mode, Options, Origin, Query,
    SourceKind, Store, Timestamp, Turn,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::memory::Settings;
use crate::metrics::{Metrics, flag, means};

pub const LANGUAGES: [Language; 3] = [Language::German, Language::Spanish, Language::French];
/// The hints there are, and what a row with them is called. The first were written once from the notes alone, up to eight
/// keywords and two questions for each, by somebody who had not seen the questions. No program makes them again. The second were written with the questions in mind and only show that the mechanism works.
pub const HINTS: [(&str, &str); 2] = [
    (
        "hints-from-passages.jsonl",
        "words and hints, questions unseen",
    ),
    (
        "hints-for-questions.jsonl",
        "words and hints, questions known",
    ),
];
/// The kind of the questions the notes do not answer.
const UNANSWERABLE: &str = "unanswerable";
/// Row over all others.
const ANSWERABLE: &str = "answerable";

#[derive(Deserialize)]
struct StoredTurn {
    conversation: String,
    title: String,
    #[serde(flatten)]
    turn: Turn,
}

#[derive(Deserialize)]
struct Question {
    question: String,
    gold: Vec<String>,
    /// `words`, `forms`, `compound`, `paraphrase` or `unanswerable`.
    kind: String,
}

/// Which questions count. Settings are chosen on the first half, which are those in the odd lines.
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Part {
    First,
    Second,
    All,
}

impl Part {
    fn has(self, index: usize) -> bool {
        match self {
            Self::First => index.is_multiple_of(2),
            Self::Second => !index.is_multiple_of(2),
            Self::All => true,
        }
    }
}

pub struct Corpus {
    questions: Vec<Question>,
    folder: PathBuf,
    store: Store,
    _directory: tempfile::TempDir,
}

fn lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path)?;
    let parse =
        |line| serde_json::from_str(line).with_context(|| format!("{}: {line}", path.display()));
    text.lines().map(parse).collect()
}

impl Corpus {
    pub fn load(root: &Path, language: Language, settings: &Settings) -> Result<Self> {
        let folder = root.join("multilingual").join(language.code());
        let directory = tempfile::tempdir()?;
        let options = Options::default()
            .languages([Language::Automatic])
            .tuning(settings.tuning.clone());
        let store = Store::open(directory.path().join("memory.db"), options)?;
        let time: Timestamp = "2026-04-01T09:00:00Z".parse()?;
        let notes: Vec<Document> = lines(&folder.join("notes.jsonl"))?;
        let notes: Vec<Document> = notes.into_iter().map(|note| note.time(time)).collect();
        store.put_documents(&notes)?;
        let mut turns: BTreeMap<(String, String), Vec<Turn>> = BTreeMap::new();
        for stored in lines::<StoredTurn>(&folder.join("turns.jsonl"))? {
            let conversation = (stored.conversation, stored.title);
            turns.entry(conversation).or_default().push(stored.turn);
        }
        for ((id, title), turns) in turns {
            store.put_turns(Conversation::new(id).title(title), &turns)?;
        }
        Ok(Self {
            questions: lines(&folder.join("questions.jsonl"))?,
            folder,
            store,
            _directory: directory,
        })
    }

    /// Replaces the hints by those of a file. Returns false when there is none for this language.
    pub fn use_hints(&self, file: &str) -> Result<bool> {
        let hints: Vec<Hint> = lines(&self.folder.join(file))?;
        let mut old = Vec::new();
        for source in self.store.sources(&Filter::default(), usize::MAX)? {
            let turns = self.store.turns(&source.id).unwrap_or_default();
            old.extend(turns.into_iter().map(|turn| Origin::Item(turn.reference)));
            if source.kind == SourceKind::Document {
                let document = self.store.document(&source.id)?;
                let stored = self.store.put_document(&document)?;
                old.extend(stored.references.into_iter().map(Origin::Item));
            }
        }
        self.store.delete_hints(&old)?;
        self.store.put_hints(&hints)?;
        Ok(!hints.is_empty())
    }

    /// Gives every passage a vector.
    #[cfg(feature = "models")]
    pub fn embed(&self, embedder: &dyn Embedder, min_similarity: Option<f64>) -> Result<()> {
        self.store.clear_vectors()?;
        self.store.embed_pending(embedder)?;
        self.store.set_min_similarity(min_similarity)?;
        Ok(())
    }

    /// The highest similarity of anything to each question that has no answer.
    #[cfg(feature = "models")]
    pub fn unanswerable_similarities(&self, embedder: &dyn Embedder) -> Result<Vec<f64>> {
        let mut found = Vec::new();
        for question in &self.questions {
            if question.kind == UNANSWERABLE {
                let vector = vector_of(embedder, &question.question)?;
                found.extend(crate::models::nearest(&self.store, &vector)?);
            }
        }
        Ok(found)
    }

    /// The means by the kind of question, and over all that have an answer.
    pub fn measure(
        &self,
        settings: &Settings,
        part: Part,
        shown: Option<Mode>,
    ) -> Result<BTreeMap<String, Metrics>> {
        self.measure_with(settings, part, shown, None)
    }

    /// The same with the vectors of a model, which `embed` has stored.
    pub fn measure_with(
        &self,
        settings: &Settings,
        part: Part,
        shown: Option<Mode>,
        embedder: Option<&dyn Embedder>,
    ) -> Result<BTreeMap<String, Metrics>> {
        let mut by_kind: BTreeMap<String, Vec<Metrics>> = BTreeMap::new();
        for (index, question) in self.questions.iter().enumerate() {
            if !part.has(index) {
                continue;
            }
            let mut query = Query::new(question.question.as_str())
                .per_source(settings.per_source)
                .fusion(settings.fusion());
            if let Some(embedder) = embedder {
                query = query.vector(vector_of(embedder, &question.question)?);
            }
            let is_answerable = question.kind != UNANSWERABLE;
            let mut metrics = Metrics::new();
            for (mode, name) in [(Mode::Ask, "ask"), (Mode::Inject, "inject")] {
                let hits = self.store.search(query.clone().mode(mode))?;
                let place = place(&hits, &question.gold);
                if shown == Some(mode) {
                    show(question, &hits, place);
                }
                metrics.insert(format!("{name}.nothing"), flag(hits.is_empty()));
                if is_answerable {
                    let within = |most| flag(place.is_some_and(|place| place < most));
                    metrics.insert(format!("{name}.first"), within(1));
                    metrics.insert(format!("{name}.in5"), within(5));
                    metrics.insert(format!("{name}.any"), within(usize::MAX));
                }
            }
            if is_answerable {
                let all = by_kind.entry(ANSWERABLE.to_owned()).or_default();
                all.push(metrics.clone());
            }
            let same = by_kind.entry(question.kind.clone()).or_default();
            same.push(metrics);
        }
        let mean = |(kind, metrics): (String, Vec<Metrics>)| (kind, means(&metrics));
        Ok(by_kind.into_iter().map(mean).collect())
    }
}

fn vector_of(embedder: &dyn Embedder, question: &str) -> Result<Vec<f32>> {
    let vector = embedder.embed_query(question);
    vector.map_err(|error| anyhow::anyhow!("the model failed: {error}"))
}

/// Where the first hit with the answer is.
fn place(hits: &[Hit], gold: &[String]) -> Option<usize> {
    hits.iter().position(|hit| {
        let mut references = std::iter::once(&hit.reference).chain(&hit.merged);
        references.any(|reference| gold.contains(&reference.to_string()))
    })
}

fn show(question: &Question, hits: &[Hit], place: Option<usize>) {
    let first = hits.first().map_or_else(String::new, |hit| {
        let evidence = hit.scores.evidence.unwrap_or(0.0);
        let similarity = hit.scores.similarity.unwrap_or(0.0);
        format!(
            "{} evidence {evidence:.2} similarity {similarity:.3}",
            hit.reference
        )
    });
    let place = place.map_or_else(|| "-".to_owned(), |place| (place + 1).to_string());
    println!(
        "{:12} {place:>3} {:60} {first}",
        question.kind, question.question
    );
}

pub const HEADER: &str = "| | first | among 5 | in 4000 characters | paraphrases among 5 | injected | injected for nothing |\n\
     |---|---:|---:|---:|---:|---:|---:|";

/// One line of the table: the shares of the answerable questions, and how often a strict search returns something for
/// one without an answer.
pub fn line(name: &str, measured: &BTreeMap<String, Metrics>) -> String {
    let of = |kind: &str, metric: &str| {
        let metrics = measured.get(kind);
        let value = metrics.and_then(|metrics| metrics.get(metric));
        value.copied().unwrap_or(f64::NAN)
    };
    format!(
        "| {name} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
        of(ANSWERABLE, "ask.first"),
        of(ANSWERABLE, "ask.in5"),
        of(ANSWERABLE, "ask.any"),
        of("paraphrase", "ask.in5"),
        of(ANSWERABLE, "inject.any"),
        1.0 - of(UNANSWERABLE, "inject.nothing"),
    )
}
