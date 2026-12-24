//! Search quality on the synthetic corpus in `tests/fixtures`. Run with `--nocapture` to see the numbers.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::{Fixture, store};
use memoryd::{Conversation, Document, Item, Mode, Query, Turn};
use serde::Deserialize;

#[derive(Deserialize)]
struct Question {
    question: String,
    /// References of which any answers the question; empty when nothing in the corpus does.
    gold: Vec<String>,
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// The files below a folder with their ids, `<collection>/<name>`, in a fixed order.
fn files(folder: &str) -> Vec<(String, String, String)> {
    let mut files = Vec::new();
    for collection in ["home", "work"] {
        let mut paths: Vec<_> = fs::read_dir(fixtures().join(folder).join(collection))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        for path in paths {
            let name = path.file_stem().unwrap().to_str().unwrap();
            files.push((
                format!("{collection}/{name}"),
                collection.to_owned(),
                fs::read_to_string(&path).unwrap(),
            ));
        }
    }
    files
}

fn corpus() -> Fixture {
    let fixture = store();
    for (id, collection, text) in files("notes") {
        let title = text.lines().next().and_then(|line| line.strip_prefix("# "));
        let document = Document {
            title: title.map(str::to_owned),
            collection: Some(collection),
            ..Document::new(id, text.clone())
        };
        fixture.store.put_document(&document).unwrap();
    }
    for (id, collection, text) in files("conversations") {
        let turns: Vec<Turn> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let conversation = Conversation {
            collection: Some(collection),
            ..Conversation::from(id)
        };
        fixture.store.put_turns(conversation, &turns).unwrap();
    }
    fixture
}

fn questions() -> Vec<Question> {
    fs::read_to_string(fixtures().join("questions.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn every_gold_reference_exists() {
    let fixture = corpus();
    for question in questions() {
        for reference in question.gold {
            let reference = reference.parse().unwrap();
            assert!(matches!(
                fixture.store.open_item(&reference),
                Ok(Item::Document(_) | Item::Turn(_))
            ));
        }
    }
}

struct Measured {
    /// Share of answerable questions with a gold reference among the first five hits.
    recall: f64,
    /// Share of answerable questions with a gold reference in first place.
    first: f64,
    /// Share of the other questions for which nothing was returned.
    abstention: f64,
}

fn measure(fixture: &Fixture, questions: &[Question], mode: Mode) -> Measured {
    let (mut found, mut first, mut answerable, mut silent) = (0, 0, 0, 0);
    for question in questions {
        let query = Query::new(question.question.as_str())
            .mode(mode)
            .limit(5)
            .budget(10_000);
        let hits = fixture.store.search(&query).unwrap();
        if question.gold.is_empty() {
            silent += usize::from(hits.is_empty());
            if !hits.is_empty() {
                println!(
                    "{mode:?} answers {:?} with {} ({:.2})",
                    question.question,
                    hits[0].reference,
                    hits[0].scores.evidence.unwrap_or(0.0)
                );
            }
            continue;
        }
        answerable += 1;
        let gold: BTreeSet<_> = question.gold.iter().map(String::as_str).collect();
        let place = hits.iter().position(|hit| {
            std::iter::once(&hit.reference)
                .chain(&hit.merged)
                .any(|reference| gold.contains(reference.to_string().as_str()))
        });
        found += usize::from(place.is_some());
        first += usize::from(place == Some(0));
        if place.is_none() {
            println!(
                "{mode:?} misses {:?}, found {:?}",
                question.question,
                common::references(&hits)
            );
        }
    }
    let share = |count: usize, of: usize| count as f64 / of as f64;
    Measured {
        recall: share(found, answerable),
        first: share(first, answerable),
        abstention: share(silent, questions.len() - answerable),
    }
}

#[test]
fn quality_does_not_fall() {
    let start = Instant::now();
    let fixture = corpus();
    let ingest = start.elapsed();
    let questions = questions();
    let start = Instant::now();
    let ask = measure(&fixture, &questions, Mode::Ask);
    let per_query = start.elapsed() / questions.len() as u32;
    let inject = measure(&fixture, &questions, Mode::Inject);
    println!("ingest {ingest:?}, query {per_query:?} on average");
    for (mode, measured) in [("ask", &ask), ("inject", &inject)] {
        println!(
            "{mode}: recall@5 {:.3}, first {:.3}, abstention {:.3}",
            measured.recall, measured.first, measured.abstention
        );
    }
    // A little below what was measured when the defaults were set: 0.900, 0.750 and 0.333 for asking, 0.500 and 1.000
    // for injecting. One question more or less is 0.0125 of recall and 0.033 of abstention.
    assert!(ask.recall >= 0.87);
    assert!(ask.first >= 0.71);
    assert!(ask.abstention >= 0.29);
    assert!(inject.recall >= 0.46);
    assert!(inject.abstention >= 0.96);
}
