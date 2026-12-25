//! Search in languages other than English: compounds, and the notes in `tests/fixtures/multilingual`.

mod common;

use std::fs;
use std::path::Path;

use common::{Fixture, document, store_with, time};
use memoryd::{Conversation, Document, Hint, Language, Mode, Options, Query, Turn};
use serde::Deserialize;
use serde::de::DeserializeOwned;

fn notes(languages: &[Language], notes: &[(&str, &str)]) -> Fixture {
    let fixture = store_with(Options::default().languages(languages));
    for (id, text) in notes {
        fixture.store.put_document(&document(id, "", text)).unwrap();
    }
    fixture
}

const CELLAR: [(&str, &str); 4] = [
    ("contract", "Der Mietvertrag läuft bis September."),
    ("key", "Der Kellerschlüssel hängt am Haken."),
    ("fair", "Das Hafenfest beginnt um zehn."),
    ("crown", "Die Krone am Zahn oben links ist neu."),
];

#[test]
fn a_word_is_found_in_the_compounds_it_is_part_of() {
    let fixture = notes(&[Language::German], &CELLAR);
    for (word, id) in [
        ("Vertrag", "contract"),
        ("Verträge", "contract"),
        ("Miete", "contract"),
        ("Schlüssel", "key"),
        ("Keller", "key"),
        ("Fest", "fair"),
        ("Hafen", "fair"),
    ] {
        assert_eq!(fixture.references(word), [format!("doc:{id}#0")], "{word}");
        // A part of a word is not the word: alone it brings nothing up that nobody asked for.
        let unasked = Query::new(word).mode(Mode::Inject);
        assert!(fixture.store.search(unasked).unwrap().is_empty(), "{word}");
    }
    // What a word contains in its middle is no part of it.
    assert!(fixture.search("Etage").is_empty());
}

#[test]
fn a_compound_is_found_as_two_words() {
    let fixture = notes(&[Language::German], &CELLAR);
    assert_eq!(fixture.references("Zahnkrone"), ["doc:crown#0"]);
    // One of its parts says too little.
    assert!(fixture.search("Königskrone").is_empty());
}

#[test]
fn the_word_itself_comes_before_a_compound() {
    let text = [
        ("long", "Der Arbeitsvertrag ist da."),
        ("short", "Der Vertrag ist da."),
    ];
    let fixture = notes(&[Language::English, Language::German], &text);
    assert_eq!(fixture.references("Vertrag"), ["doc:short#0", "doc:long#0"]);
}

#[test]
fn languages_that_do_not_join_words_have_no_parts() {
    let fixture = notes(&[Language::English], &CELLAR);
    assert!(fixture.search("Vertrag").is_empty());
    let entries = "SELECT count(*) FROM passages_fts_docsize WHERE hex(sz) NOT LIKE '%00'";
    assert_eq!(fixture.count(entries), 0);
}

/// A long passage has some of the words of any question by chance, so it needs more of them.
#[test]
fn a_short_passage_needs_less_when_nobody_asked() {
    let short = "The ferry to the island leaves at nine.";
    let long = format!(
        "{short} {}",
        "Then follows a report about other matters. ".repeat(20)
    );
    let fixture = notes(&[Language::English], &[("short", short), ("long", &long)]);
    let question = Query::new("Which ferry leaves for Quillhaven?").mode(Mode::Inject);
    let hits = fixture.store.search(question).unwrap();
    assert_eq!(common::references(&hits), ["doc:short#0"]);
    // One word is not enough, however rare it is.
    let question = Query::new("ferry Quillhaven").mode(Mode::Inject);
    assert!(fixture.store.search(question).unwrap().is_empty());
}

#[derive(Deserialize)]
struct Said {
    conversation: String,
    #[serde(flatten)]
    turn: Turn,
}

#[derive(Deserialize)]
struct Question {
    question: String,
    /// References of which any answers the question; empty when nothing does.
    gold: Vec<String>,
}

fn lines<T: DeserializeOwned>(language: Language, file: &str) -> Vec<T> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/multilingual");
    let path = folder.join(language.code()).join(file);
    let text = fs::read_to_string(path).unwrap();
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn corpus(language: Language) -> Fixture {
    let fixture = store_with(Options::default().languages([language]));
    let notes: Vec<Document> = lines(language, "notes.jsonl");
    let at = time("2026-04-01T09:00:00Z");
    let notes: Vec<Document> = notes.into_iter().map(|note| note.time(at)).collect();
    fixture.store.put_documents(&notes).unwrap();
    if language == Language::German {
        for said in lines::<Said>(language, "turns.jsonl") {
            let conversation = Conversation::new(said.conversation);
            fixture.store.put_turns(conversation, &[said.turn]).unwrap();
        }
    }
    fixture
}

/// The share of the answerable questions with an answer among the hits, and that of the others with any hit.
fn measure(fixture: &Fixture, questions: &[Question], query: Query) -> (f64, f64) {
    let (mut found, mut answerable, mut wrong) = (0, 0, 0);
    for question in questions {
        let query = Query {
            text: question.question.clone(),
            ..query.clone()
        };
        let hits = common::references(&fixture.store.search(query).unwrap());
        if question.gold.is_empty() {
            wrong += usize::from(!hits.is_empty());
        } else {
            answerable += 1;
            found += usize::from(hits.iter().any(|hit| question.gold.contains(hit)));
        }
    }
    let others = questions.len() - answerable;
    (
        found as f64 / answerable as f64,
        wrong as f64 / others as f64,
    )
}

/// The floors are a little under what was measured when the rules were chosen, see `docs/decisions.md`.
#[test]
fn questions_in_other_languages_are_answered() {
    for (language, asked, unasked) in [
        (Language::German, 0.87, 0.28),
        (Language::Spanish, 0.9, 0.5),
        (Language::French, 0.85, 0.45),
    ] {
        let fixture = corpus(language);
        let questions: Vec<Question> = lines(language, "questions.jsonl");
        let five = measure(&fixture, &questions, Query::new("").limit(5));
        assert!(five.0 >= asked, "{language:?} {five:?}");
        let inject = measure(&fixture, &questions, Query::new("").mode(Mode::Inject));
        assert!(inject.0 >= unasked, "{language:?} {inject:?}");
        assert!(inject.1 < 0.04, "{language:?} {inject:?}");
    }
}

/// One set of hints was written from the notes alone, the other with the questions in mind: that one shows that the mechanism
/// works, and not what to expect of it.
#[test]
fn hints_answer_what_the_words_of_a_note_do_not() {
    let fixture = corpus(Language::German);
    let questions: Vec<Question> = lines(Language::German, "questions.jsonl");
    let inject = Query::new("").mode(Mode::Inject);
    let without = measure(&fixture, &questions, inject.clone());
    for (file, gain) in [
        ("hints-from-passages.jsonl", 0.3),
        ("hints-for-questions.jsonl", 0.4),
    ] {
        let hints: Vec<Hint> = lines(Language::German, file);
        let fixture = corpus(Language::German);
        fixture.store.put_hints(&hints).unwrap();
        let with = measure(&fixture, &questions, inject.clone());
        assert!(with.0 >= without.0 + gain, "{file} {without:?} {with:?}");
        assert!(with.1 < 0.1, "{file} {with:?}");
    }
}
