//! Search quality on the synthetic corpora in `tests/fixtures`. Run with `--nocapture` to see the numbers.
//!
//! - The main corpus has notes and conversations of similar length.
//! - `mixed` has notes of about a thousand characters among short chat turns, as real stores do.
//! - `memories` has a hundred and fifty short sentences about one person, as memory layers store them.
//! - `languages` has notes in German and Spanish, with questions that repeat their words and questions that share none.
//! - `graph` adds facts to the main corpus, with questions whose words are in a fact and not in the text.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{Fixture, store};
use memoryd::{
    Channels, Conversation, Document, Entity, Item, Language, Mode, Object, Observation, Options,
    Origin, PassageVector, Query, Turn,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Deserialize)]
struct Question {
    question: String,
    /// References of which any answers the question; empty when nothing in the corpus does.
    gold: Vec<String>,
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn lines<T: DeserializeOwned>(path: impl AsRef<Path>) -> Vec<T> {
    fs::read_to_string(fixtures().join(path))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The files of a folder in a fixed order, with their ids: the name, behind the collection if there is one.
fn files(folder: &str, collection: Option<&str>) -> Vec<(String, PathBuf)> {
    let folder = fixtures().join(folder).join(collection.unwrap_or_default());
    let mut paths: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    let id = |path: &PathBuf| {
        let name = path.file_stem().unwrap().to_str().unwrap();
        collection.map_or(name.to_owned(), |label| format!("{label}/{name}"))
    };
    paths.into_iter().map(|path| (id(&path), path)).collect()
}

fn add(fixture: &Fixture, root: &str, collection: Option<&str>) {
    let collection_of = || collection.map(str::to_owned);
    for (id, path) in files(&format!("{root}notes"), collection) {
        let text = fs::read_to_string(path).unwrap();
        let title = text.lines().next().and_then(|line| line.strip_prefix("# "));
        let document = Document {
            title: title.map(str::to_owned),
            collection: collection_of(),
            ..Document::new(id, text.clone())
        };
        fixture.store.put_document(&document).unwrap();
    }
    for (id, path) in files(&format!("{root}conversations"), collection) {
        let conversation = Conversation {
            collection: collection_of(),
            ..Conversation::from(id)
        };
        let turns: Vec<Turn> = lines(path);
        fixture.store.put_turns(conversation, &turns).unwrap();
    }
}

fn main_corpus() -> Fixture {
    let fixture = store();
    for collection in ["home", "work"] {
        add(&fixture, "", Some(collection));
    }
    fixture
}

fn mixed_corpus() -> Fixture {
    let fixture = store();
    add(&fixture, "mixed/", None);
    fixture
}

/// The main corpus with facts: the ones the questions are about, and one for every turn that only says who wrote it, as
/// an importer would add them.
fn graph_corpus() -> Fixture {
    let fixture = main_corpus();
    for entity in lines::<Entity>("graph/entities.jsonl") {
        fixture.store.put_entity(&entity).unwrap();
    }
    let mut facts: Vec<Observation> = lines("graph/facts.jsonl");
    for (id, path) in files("conversations", Some("work")) {
        for (n, turn) in lines::<Turn>(path).into_iter().enumerate() {
            let Some(author) = turn.author else { continue };
            facts.push(Observation {
                at: turn.time,
                source: Some(Origin::Item(format!("turn:{id}#{n}").parse().unwrap())),
                ..Observation::new(
                    format!("person:{}", author.to_lowercase()),
                    "wrote_in",
                    Object::value(id.clone()),
                )
            });
        }
    }
    fixture.store.observe(&facts).unwrap();
    fixture
}

#[test]
fn every_gold_reference_exists() {
    for (fixture, questions) in [
        (main_corpus(), "questions.jsonl"),
        (main_corpus(), "graph/questions.jsonl"),
        (mixed_corpus(), "mixed/questions.jsonl"),
    ] {
        for question in lines::<Question>(questions) {
            for reference in question.gold {
                let item = fixture.store.open_item(&reference.parse().unwrap());
                assert!(
                    matches!(item, Ok(Item::Document(_) | Item::Turn(_))),
                    "{reference}"
                );
            }
        }
    }
}

#[derive(Debug)]
struct Measured {
    /// Share of answerable questions with a gold reference among the first five passages.
    recall: f64,
    /// Share of answerable questions with a gold reference in first place.
    first: f64,
    /// Share of the other questions for which nothing was returned.
    abstention: f64,
}

fn measure(fixture: &Fixture, questions: &str, mode: Mode, channels: Channels) -> Measured {
    let (mut found, mut first, mut silent) = (0, 0, 0);
    let questions: Vec<Question> = lines(questions);
    let (unanswerable, answerable): (Vec<_>, Vec<_>) = questions
        .iter()
        .partition(|question| question.gold.is_empty());
    let search = |question: &Question| {
        let query = Query {
            channels,
            ..Query::new(question.question.as_str())
                .mode(mode)
                .limit(5)
                .budget(10_000)
        };
        fixture.store.search(&query).unwrap()
    };
    for question in &unanswerable {
        let hits = search(question);
        silent += usize::from(hits.is_empty());
        if let Some(hit) = hits.first() {
            println!(
                "{mode:?} answers {:?} with {} ({:.2})",
                question.question,
                hit.reference,
                hit.scores.evidence.unwrap_or(0.0)
            );
        }
    }
    for question in &answerable {
        let hits = search(question);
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
    let measured = Measured {
        recall: share(found, answerable.len()),
        first: share(first, answerable.len()),
        abstention: share(silent, unanswerable.len()),
    };
    println!("{mode:?} {measured:.3?}");
    measured
}

// The floors below are a little under what was measured when the defaults were set; the numbers are in
// `docs/benchmarks.md`.

#[test]
fn quality_does_not_fall() {
    let fixture = main_corpus();
    let measure = |mode| measure(&fixture, "questions.jsonl", mode, Channels::default());
    let ask = measure(Mode::Ask);
    assert!(ask.recall >= 0.9);
    assert!(ask.first >= 0.71);
    assert!(ask.abstention >= 0.29);
    let inject = measure(Mode::Inject);
    assert!(inject.recall >= 0.45);
    assert!(inject.abstention >= 0.96);
}

#[test]
fn long_notes_are_found_among_short_turns() {
    let fixture = mixed_corpus();
    let measure = |mode| measure(&fixture, "mixed/questions.jsonl", mode, Channels::default());
    let ask = measure(Mode::Ask);
    assert!(ask.recall >= 0.95);
    assert!(ask.first >= 0.8);
    assert!(ask.abstention >= 0.37);
    let inject = measure(Mode::Inject);
    assert!(inject.recall >= 0.72);
    assert!(inject.abstention >= 0.95);
}

/// What a memory layer stores: a hundred and fifty sentences that all begin with the name of the user.
fn memories() -> Fixture {
    let fixture = store();
    let documents: Vec<Document> = lines("memories/memories.jsonl");
    fixture.store.put_documents(&documents).unwrap();
    fixture
}

#[test]
fn short_memories_about_one_person_are_found() {
    let fixture = memories();
    let measure = |mode| {
        measure(
            &fixture,
            "memories/questions.jsonl",
            mode,
            Channels::default(),
        )
    };
    let ask = measure(Mode::Ask);
    assert!(ask.recall >= 0.95);
    assert!(ask.first >= 0.7);

    // The name is in every memory. Alone, or with a word nobody has written, it is all there is to go by.
    for question in ["Lina", "Tell me about Lina", "What hobbies does Lina have?"] {
        assert!(!fixture.search(question).is_empty(), "{question}");
        let unasked = Query::new(question).mode(Mode::Inject);
        assert!(
            fixture.store.search(unasked).unwrap().is_empty(),
            "{question}"
        );
    }
    // Next to a rarer word it does not count.
    assert_eq!(fixture.search("Lina hazelnuts").len(), 1);
}

#[derive(Deserialize)]
struct Translated {
    #[serde(flatten)]
    question: Question,
    /// Whether it shares no word with the note that answers it.
    paraphrase: bool,
}

/// Questions without a word in common are answered by vectors alone. These stand in for those of a model: a note points
/// into a direction of its own, and the question about it mostly into the same.
#[test]
fn paraphrases_are_found_by_their_vectors() {
    for (code, language) in [("de", Language::German), ("es", Language::Spanish)] {
        let fixture = common::store_with(Options::default().languages([language]));
        let notes: Vec<Document> = lines(format!("languages/{code}.jsonl"));
        fixture.store.put_documents(&notes).unwrap();
        let direction = |reference: &str, noise: f32| -> Vec<f32> {
            let known = |note: &Document| reference == format!("doc:{}#0", note.id);
            let note = |note| if known(note) { 1.0 } else { noise };
            notes.iter().map(note).collect()
        };
        let pending = fixture.store.pending_vectors(100).unwrap();
        let vectors: Vec<_> = pending
            .into_iter()
            .map(|p| {
                let vector = direction(&p.reference.to_string(), 0.0);
                PassageVector::new(p.reference, vector)
            })
            .collect();
        for question in lines::<Translated>(format!("languages/{code}-questions.jsonl")) {
            let gold = &question.question.gold[0];
            let text = question.question.question.as_str();
            fixture.store.clear_vectors().unwrap();
            let by_words = fixture.references(text);
            assert_eq!(by_words.contains(gold), !question.paraphrase, "{text}");

            fixture.store.put_vectors("test", &vectors).unwrap();
            let query = Query::new(text).vector(direction(gold, 0.2));
            let hits = fixture.store.search(&query).unwrap();
            assert!(common::references(&hits[..3]).contains(gold), "{text}");
            if question.paraphrase {
                let unasked = query.mode(Mode::Inject);
                assert!(fixture.store.search(&unasked).unwrap().is_empty(), "{text}");
                fixture.store.set_min_similarity(Some(0.7)).unwrap();
                let hits = fixture.store.search(&unasked).unwrap();
                assert_eq!(common::references(&hits), [gold.as_str()], "{text}");
                // Something else stays out, however much nearer to one note than to the others it is.
                let unrelated = Query::new("Mongolia").mode(Mode::Inject);
                let unrelated = unrelated.vector(direction(gold, 0.6));
                assert!(fixture.store.search(unrelated).unwrap().is_empty());
            }
        }
    }
}

#[test]
fn facts_help_the_questions_that_need_them_and_harm_no_other() {
    let without = Channels {
        graph: false,
        ..Channels::default()
    };
    let fixture = graph_corpus();
    let measure = |questions, channels| measure(&fixture, questions, Mode::Ask, channels);

    let needs_facts = "graph/questions.jsonl";
    let (before, after) = (
        measure(needs_facts, without),
        measure(needs_facts, Channels::default()),
    );
    assert!(after.recall >= 0.9);
    assert!(after.recall > before.recall);
    assert!(after.first > before.first);
    assert!(after.abstention >= before.abstention);

    let needs_none = "questions.jsonl";
    let (before, after) = (
        measure(needs_none, without),
        measure(needs_none, Channels::default()),
    );
    assert!(after.recall >= before.recall);
    assert!(after.first >= before.first);
    assert!(after.abstention >= before.abstention);
}
