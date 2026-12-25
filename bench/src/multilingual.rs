//! The invented notes in German, Spanish and French in `tests/fixtures/multilingual`: what a question finds by words, with
//! hints, and with vectors, when somebody asked and when nobody did.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use memoryd::{
    Conversation, Document, Hint, Hit, Language, Mode, Options, Query, Store, Timestamp, Turn,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::memory::Settings;
use crate::metrics::{Metrics, flag, means};

pub const LANGUAGES: [Language; 3] = [Language::German, Language::Spanish, Language::French];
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
    hints: Vec<Hint>,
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
            .languages([language])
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
            hints: lines(&folder.join("hints.jsonl"))?,
            store,
            _directory: directory,
        })
    }

    /// Returns false when nobody wrote any for this language.
    pub fn add_hints(&self) -> Result<bool> {
        self.store.put_hints(&self.hints)?;
        Ok(!self.hints.is_empty())
    }

    /// The means by the kind of question, and over all that have an answer.
    pub fn measure(
        &self,
        settings: &Settings,
        part: Part,
        shown: Option<Mode>,
    ) -> Result<BTreeMap<String, Metrics>> {
        let mut by_kind: BTreeMap<String, Vec<Metrics>> = BTreeMap::new();
        for (index, question) in self.questions.iter().enumerate() {
            if !part.has(index) {
                continue;
            }
            let query = Query::new(question.question.as_str())
                .per_source(settings.per_source)
                .fusion(settings.fusion());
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
