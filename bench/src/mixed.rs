//! The invented notes in English, German and Spanish in `tests/fixtures/multilingual/mixed`, all in one store: what a question finds by words and with vectors, asked once and asked again in the other
//! languages and in other words.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use memoryd::{Document, Embedder, Hit, Language, Mode, Options, Phrasing, Query, Store};
use serde::Deserialize;

use crate::metrics::percentile;

/// From the easiest kind on. The last one has no answer.
const KINDS: [&str; 7] = [
    "words",
    "forms",
    "compound",
    "identifier",
    "shared name",
    "paraphrase",
    "across",
];
const UNANSWERABLE: &str = "unanswerable";
/// Every search is timed this many times.
const REPEATED: usize = 5;

#[derive(Deserialize)]
struct Question {
    question: String,
    /// References of which any answers the question.
    gold: Vec<String>,
    /// One of [`KINDS`]. `across` is a question in another language that shares no word with its note, `shared name` one that
    /// shares only a name or an identifier.
    kind: String,
    /// The question in the two other languages, and in other words of its own.
    also: Vec<String>,
}

pub struct Mixed {
    questions: Vec<Question>,
    store: Store,
    _directory: tempfile::TempDir,
}

impl Mixed {
    pub fn load(fixtures: &Path, language: Language) -> Result<Self> {
        let folder = fixtures.join("multilingual/mixed");
        let read = |name: &str| fs::read_to_string(folder.join(name)).context(name.to_owned());
        let directory = tempfile::tempdir()?;
        let store = Store::open(
            directory.path().join("memory.db"),
            Options::default().languages([language]),
        )?;
        let notes = read("notes.jsonl")?;
        let notes = notes.lines().map(serde_json::from_str::<Document>);
        store.put_documents(&notes.collect::<Result<Vec<_>, _>>()?)?;
        let questions = read("questions.jsonl")?;
        let questions = questions.lines().map(serde_json::from_str);
        Ok(Self {
            questions: questions.collect::<Result<_, _>>()?,
            store,
            _directory: directory,
        })
    }

    #[cfg_attr(not(feature = "models"), expect(dead_code, reason = "needs a model"))]
    pub fn embed(&self, embedder: &dyn Embedder, min_similarity: Option<f64>) -> Result<()> {
        self.store.embed_pending(embedder)?;
        self.store.set_min_similarity(min_similarity)?;
        Ok(())
    }

    /// Prints a row for a single phrasing and one for all of them.
    pub fn print(&self, name: &str, embedder: Option<&dyn Embedder>, show: bool) -> Result<()> {
        for (phrased, how) in [(false, "one phrasing"), (true, "four phrasings")] {
            let mut found: BTreeMap<(&str, Asked), Vec<f64>> = BTreeMap::new();
            let mut times = Vec::new();
            for question in &self.questions {
                for (mode, of) in [(Mode::Ask, Asked::Ask), (Mode::Inject, Asked::Inject)] {
                    let start = Instant::now();
                    let mut hits = Vec::new();
                    for _ in 0..REPEATED {
                        hits = self
                            .store
                            .search(query(question, embedder, phrased)?.mode(mode))?;
                    }
                    if of == Asked::Ask {
                        times.push(start.elapsed().as_secs_f64() * 1000.0 / REPEATED as f64);
                    }
                    let place = place(&hits, &question.gold);
                    let is_found = match (question.kind.as_str(), of) {
                        (UNANSWERABLE, _) => !hits.is_empty(),
                        (_, Asked::Ask) => place.is_some_and(|place| place < 5),
                        (_, Asked::Inject) => place.is_some(),
                    };
                    let kind = found.entry((&question.kind, of)).or_default();
                    kind.push(f64::from(u8::from(is_found)));
                    if show && of == Asked::Ask {
                        let first = hits.first().map(|hit| hit.reference.to_string());
                        println!(
                            "{:12} {:>3} {:60} {}",
                            question.kind,
                            place.map_or("-".to_owned(), |place| (place + 1).to_string()),
                            question.question,
                            first.unwrap_or_default()
                        );
                    }
                }
            }
            times.sort_by(f64::total_cmp);
            let mean = |kind: &str, of| {
                let all = found.get(&(kind, of)).map_or(&[][..], Vec::as_slice);
                format!("{:.3}", all.iter().sum::<f64>() / all.len() as f64)
            };
            let mut cells: Vec<String> = KINDS.iter().map(|kind| mean(kind, Asked::Ask)).collect();
            cells.push(mean("across", Asked::Inject));
            cells.push(mean(UNANSWERABLE, Asked::Ask));
            cells.push(mean(UNANSWERABLE, Asked::Inject));
            cells.push(format!("{:.2}", percentile(&times, 0.5)));
            println!("| {name}, {how} | {} |", cells.join(" | "));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Asked {
    Ask,
    Inject,
}

fn query(question: &Question, embedder: Option<&dyn Embedder>, phrased: bool) -> Result<Query> {
    let vector = |text: &str| -> Result<Option<Vec<f32>>> {
        let vector = embedder.map(|embedder| embedder.embed_query(text));
        let vector = vector.transpose();
        vector.map_err(|error| anyhow::anyhow!("the model failed: {error}"))
    };
    let mut query = Query::new(question.question.as_str());
    query.vector = vector(&question.question)?;
    if phrased {
        for text in &question.also {
            let mut phrasing = Phrasing::new(text.as_str());
            phrasing.vector = vector(text)?;
            query.phrasings.push(phrasing);
        }
    }
    Ok(query)
}

fn place(hits: &[Hit], gold: &[String]) -> Option<usize> {
    hits.iter()
        .position(|hit| gold.contains(&hit.reference.to_string()))
}

pub fn header() -> String {
    let kinds = KINDS.map(|kind| format!(" {kind} |")).concat();
    format!(
        "| |{kinds} across, injected | something for nothing | injected for nothing | ms |\n|---|{}",
        "---:|".repeat(KINDS.len() + 4)
    )
}
