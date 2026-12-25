//! Search in languages other than English: compounds, and the notes in `tests/fixtures/multilingual`.

mod common;

use std::fs;
use std::path::Path;

use common::{Fixture, document, store_with, time};
use memoryd::{Conversation, Document, Hint, Language, Mode, Options, Origin, Query, Stats, Turn};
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
/// The words that the compounds above are made of.
const WORDS: [(&str, &str); 3] = [
    (
        "words1",
        "Die Miete steigt, und ein Vertrag ist ein Vertrag.",
    ),
    ("words2", "Im Keller war ein Schlüssel."),
    ("words3", "Am Hafen war ein Fest."),
];

#[test]
fn a_word_is_found_in_the_compounds_it_is_part_of() {
    let fixture = notes(&[Language::German], &[&CELLAR[..], &WORDS].concat());
    for (word, id) in [
        ("Vertrag", "contract"),
        ("Verträge", "contract"),
        ("Miete", "contract"),
        ("Schlüssel", "key"),
        ("Keller", "key"),
        ("Fest", "fair"),
        ("Hafen", "fair"),
    ] {
        // The word itself comes first.
        let compound = format!("doc:{id}#0");
        assert_eq!(
            fixture.references(word)[1..],
            std::slice::from_ref(&compound)[..],
            "{word}"
        );
        // A part of a word is not the word: alone it brings nothing up that nobody asked for.
        let unasked = Query::new(word).mode(Mode::Inject);
        let unasked = common::references(&fixture.store.search(unasked).unwrap());
        assert!(!unasked.contains(&compound), "{word}");
    }
    // What a word contains in its middle is no part of it.
    assert!(fixture.search("Etage").is_empty());
}

/// Nothing says that a word is a compound when its other part is no word of the store.
#[test]
fn a_compound_needs_both_its_parts_as_words() {
    let fixture = notes(&[Language::German], &CELLAR);
    assert!(fixture.search("Vertrag").is_empty());
    // The query has words too.
    assert_eq!(fixture.references("Vertrag zur Miete"), ["doc:contract#0"]);
}

/// Words that only look like a part of another one, in stores that have many other words.
#[test]
fn a_word_that_ends_like_another_is_not_its_compound() {
    let unrelated = [
        (
            "Tisch",
            "Das Tool läuft automatisch und ist sehr praktisch.",
        ),
        ("Ente", "Die Dokumente und Medikamente liegen im Schrank."),
        ("Reis", "Der Kaufpreis wurde im Landkreis festgelegt."),
        ("Kunde", "Die Antwort kam nach einer Millisekunde."),
        ("Stern", "Meine Schwestern kommen morgen zu Besuch."),
        ("Dung", "Die Entscheidung über die Einladung steht aus."),
        ("Ring", "Das Monitoring im Engineering wurde verbessert."),
        ("Essen", "Seine Interessen sind Musik und Sport."),
        ("Elle", "Die Schnittstelle an der Haltestelle ist defekt."),
        ("Ende", "Die entsprechende Folie ist spannende Lektüre."),
        ("Interesse", "Im Internet stand, wo wir heute essen gehen."),
        ("Kontrolle", "Das Konto spielt dabei keine Rolle."),
        ("Urinstinkt", "Die Urinprobe stinkt nicht."),
        ("Staubecken", "Staub liegt in allen Ecken."),
        (
            "Alternative",
            "Im Alter helfen native Sprecher beim Lernen.",
        ),
        ("Dokumente", "Die Doku über Mentoren lief gestern."),
        ("Nehmen", "Das Unternehmen liegt unter dem Durchschnitt."),
        ("Bank", "Das Bankett war ein Erfolg."),
    ];
    for languages in [
        &[Language::German][..],
        &[Language::English, Language::German],
    ] {
        for (word, text) in unrelated {
            let mut all = CELLAR.to_vec();
            all.extend(WORDS);
            all.push(("unrelated", text));
            let fixture = notes(languages, &all);
            assert!(fixture.search(word).is_empty(), "{word}: {text}");
        }
    }
}

#[test]
fn english_words_have_no_parts() {
    let english = [
        ("box", "The cardboard box is in the attic."),
        ("card", "This is the card, and that is the board."),
    ];
    for languages in [
        &[Language::German][..],
        &[Language::English, Language::German],
    ] {
        let fixture = notes(languages, &english);
        assert_eq!(fixture.references("card"), ["doc:card#0"]);
        assert_eq!(fixture.references("board"), ["doc:card#0"]);
    }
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
        ("work", "Die Arbeit ist getan."),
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
    read(&folder.join(language.code()).join(file))
}

fn read<T: DeserializeOwned>(path: &Path) -> Vec<T> {
    let text = fs::read_to_string(path).unwrap();
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The notes in a language, in a store that is told it or, with [`Language::Automatic`], has to find out.
fn corpus(language: Language, told: Language) -> Fixture {
    let fixture = store_with(Options::default().languages([told]));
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
        (Language::German, 0.82, 0.24),
        (Language::Spanish, 0.9, 0.5),
        (Language::French, 0.85, 0.45),
    ] {
        let questions: Vec<Question> = lines(language, "questions.jsonl");
        for told in [Language::Automatic, language] {
            let fixture = corpus(language, told);
            let five = measure(&fixture, &questions, Query::new("").limit(5));
            assert!(five.0 >= asked, "{language:?} {told:?} {five:?}");
            let inject = measure(&fixture, &questions, Query::new("").mode(Mode::Inject));
            assert!(inject.0 >= unasked, "{language:?} {told:?} {inject:?}");
            assert!(inject.1 < 0.04, "{language:?} {told:?} {inject:?}");
        }
    }
}

/// One set of hints was written from the notes alone, the other with the questions in mind: that one shows that the mechanism
/// works, and not what to expect of it.
#[test]
fn hints_answer_what_the_words_of_a_note_do_not() {
    let fixture = corpus(Language::German, Language::Automatic);
    let questions: Vec<Question> = lines(Language::German, "questions.jsonl");
    let inject = Query::new("").mode(Mode::Inject);
    let without = measure(&fixture, &questions, inject.clone());
    for (file, gain) in [
        ("hints-from-passages.jsonl", 0.3),
        ("hints-for-questions.jsonl", 0.4),
    ] {
        let hints: Vec<Hint> = lines(Language::German, file);
        let fixture = corpus(Language::German, Language::Automatic);
        fixture.store.put_hints(&hints).unwrap();
        let with = measure(&fixture, &questions, inject.clone());
        assert!(with.0 >= without.0 + gain, "{file} {without:?} {with:?}");
        assert!(with.1 < 0.1, "{file} {with:?}");
    }
}

fn detected(stats: &Stats) -> Vec<(&'static str, u64)> {
    let detected = stats.detected.iter();
    detected
        .map(|found| (found.language.map_or("-", Language::code), found.passages))
        .collect()
}

/// Notes in English, German and Spanish in one store that nobody told anything.
fn mixed() -> (Fixture, Vec<MixedQuestion>) {
    let folder =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/multilingual/mixed");
    let fixture = common::store();
    let notes: Vec<Document> = read(&folder.join("notes.jsonl"));
    fixture.store.put_documents(&notes).unwrap();
    (fixture, read(&folder.join("questions.jsonl")))
}

#[derive(Deserialize)]
struct MixedQuestion {
    question: String,
    gold: Vec<String>,
    kind: String,
    /// The question in the other two languages, and in other words of its own.
    also: Vec<String>,
}

#[test]
fn languages_are_told_apart_in_one_store() {
    let (fixture, questions) = mixed();
    let stats = fixture.store.stats().unwrap();
    assert_eq!(stats.languages, [Language::Automatic]);
    assert_eq!(detected(&stats), [("en", 10), ("de", 9), ("es", 6)]);
    for MixedQuestion {
        question,
        gold,
        kind,
        ..
    } in &questions
    {
        let hits = common::references(&fixture.store.search(question.as_str()).unwrap());
        match kind.as_str() {
            "words" | "forms" | "compound" | "identifier" | "shared name" => {
                assert_eq!(hits.first(), gold.first(), "{question}");
            }
            // The words say nothing about the answer. If this fails, words have learnt to translate.
            "across" => assert!(!hits.contains(&gold[0]), "{question}"),
            _ => {}
        }
        let unasked = Query::new(question.as_str()).mode(Mode::Inject);
        if kind == "unanswerable" {
            assert!(
                fixture.store.search(unasked).unwrap().is_empty(),
                "{question}"
            );
        }
    }
}

#[test]
fn a_question_in_several_languages_is_answered_across_them() {
    let (fixture, questions) = mixed();
    for question in questions {
        let query = Query::new(question.question.as_str()).phrasings(&question.also);
        let hits = fixture.store.search(query.clone()).unwrap();
        if let Some(gold) = question.gold.first() {
            assert_eq!(
                &hits[0].reference.to_string(),
                gold,
                "{}",
                question.question
            );
        }
        if question.kind == "across" {
            assert!(hits[0].phrasing > Some(0), "{}", question.question);
        }
        if question.kind == "unanswerable" {
            let unasked = fixture.store.search(query.mode(Mode::Inject)).unwrap();
            assert!(unasked.is_empty(), "{}", question.question);
        }
    }
}

/// Whatever a passage was taken for, each of its words finds it. A store is only given one passage in each language, so that
/// all of them are asked for.
#[test]
fn every_word_finds_its_passage_as_it_is_written() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/multilingual");
    #[derive(Deserialize)]
    struct Sentence {
        text: String,
    }
    let sentences: Vec<Sentence> = read(&folder.join("sentences.jsonl"));
    let fixture = common::store();
    let texts = sentences.iter().map(|sentence| sentence.text.as_str());
    let texts: Vec<&str> = texts
        .chain(["Отчёт лежит на столе.", "Η αναφορά είναι έτοιμη."])
        .collect();
    for (n, text) in texts.iter().enumerate() {
        let note = Document::new(n.to_string(), *text);
        fixture.store.put_document(&note).unwrap();
    }
    for (n, text) in texts.iter().enumerate() {
        let words = text.split(|c: char| !c.is_alphanumeric());
        for word in words.filter(|word| word.chars().count() > 2) {
            let query = Query::new(word).no_budget().limit(100);
            let hits = common::references(&fixture.store.search(query).unwrap());
            assert!(hits.contains(&format!("doc:{n}#0")), "{word}: {text}");
        }
    }
}

/// `casas` and `cases` have a stem in common, and `Rate` and `rates` a language each. A stem is only one in its language.
#[test]
fn stems_of_one_language_are_not_those_of_another() {
    let fixture = common::store();
    for (id, text) in [
        ("case", "The case was closed after the hearing."),
        ("casa", "Las casas de la playa son de mi abuela."),
        ("miet", "Die Mieten in der Stadt sind zu hoch."),
        ("meter", "The meter is in the cellar of the house."),
        ("war", "The civil war ended after four years."),
    ] {
        let note = document(id, "", text);
        fixture.store.put_document(&note).unwrap();
    }
    for (question, note) in [
        ("La casa de la playa", "doc:casa#0"),
        ("Which cases are closed?", "doc:case#0"),
        ("Die Miete ist zu hoch", "doc:miet#0"),
        ("meters", "doc:meter#0"),
        // `war` is a word without meaning in German only.
        ("Which war was a civil one?", "doc:war#0"),
    ] {
        // Another one may follow, but has nothing to say on its own.
        assert_eq!(fixture.references(question)[0], note, "{question}");
        let unasked = Query::new(question).mode(Mode::Inject).min_evidence(0.6);
        let hits = fixture.store.search(unasked).unwrap();
        assert_eq!(common::references(&hits), [note], "{question}");
    }
}

/// A store in English is what it was before there were others.
#[test]
fn a_store_in_english_has_nothing_of_other_languages() {
    let fixture = common::store();
    let told = store_with(Options::default().languages([Language::English]));
    for store in [&fixture.store, &told.store] {
        store
            .put_document(&document(
                "a",
                "The contract",
                "The rental contract ends in September. It was signed in Los Angeles.",
            ))
            .unwrap();
    }
    for store in [&fixture, &told] {
        assert_eq!(store.count("SELECT count(*) FROM passage_languages"), 0);
        assert_eq!(store.count("SELECT count(*) FROM words"), 0);
        assert_eq!(
            store.count("SELECT count(*) FROM meta WHERE key LIKE 'passages:%'"),
            0
        );
    }
    let index = "SELECT sum(length(block)) FROM passages_fts_data";
    assert_eq!(fixture.count(index), told.count(index));
}

#[test]
fn what_was_counted_goes_with_its_passages() {
    let fixture = common::store();
    let store = &fixture.store;
    store
        .put_document(&document("a", "", "Der Vertrag ist unterschrieben."))
        .unwrap();
    store
        .put_turns(
            "chat",
            &[
                Turn::new("user", "Wann kommt der Schornsteinfeger?"),
                // Like the turn before.
                Turn::new("assistant", "Dienstag"),
            ],
        )
        .unwrap();
    assert_eq!(detected(&store.stats().unwrap()), [("de", 3)]);
    store
        .put_document(&document("a", "", "The contract has been signed."))
        .unwrap();
    assert_eq!(detected(&store.stats().unwrap()), [("de", 2), ("en", 1)]);
    // Hints can be in another language than what they are for.
    store
        .put_hints(&[Hint::new(
            Origin::Source("a".to_owned()),
            "Wo ist der Mietvertrag und was steht in dem Vertrag?",
        )])
        .unwrap();
    assert_eq!(detected(&store.stats().unwrap()), [("de", 3), ("en", 1)]);
    assert_eq!(fixture.references("Mietverträge"), ["doc:a#1"]);
    store.delete_source("chat").unwrap();
    store.delete_source("a").unwrap();
    assert_eq!(detected(&store.stats().unwrap()), []);
}

#[test]
fn a_list_of_languages_is_a_restriction() {
    let fixture = store_with(Options::default().languages([Language::German, Language::English]));
    let store = &fixture.store;
    for (id, text) in [
        ("de", "Der Vertrag ist da."),
        ("en", "The contracts are here."),
        ("es", "Las llaves están en la caja."),
    ] {
        store.put_document(&document(id, "", text)).unwrap();
    }
    // What is in neither language is taken for the first one.
    assert_eq!(detected(&store.stats().unwrap()), [("de", 2), ("en", 1)]);
    store.set_languages(&[Language::Automatic]).unwrap();
    assert_eq!(
        detected(&store.stats().unwrap()),
        [("en", 1), ("de", 1), ("es", 1)]
    );
    assert!(
        store
            .set_languages(&[Language::Automatic, Language::German])
            .is_err()
    );
    store.set_languages(&[]).unwrap();
    assert_eq!(detected(&store.stats().unwrap()), [("-", 3)]);
    assert_eq!(fixture.references("contracts"), ["doc:en#0"]);
}

/// In Polish, Czech and Turkish, for which there is no stemmer, the ends of words are left out.
#[test]
fn words_without_a_stemmer_are_found_with_other_endings() {
    let fixture = common::store();
    for (id, text) in [
        ("pl", "Pamiętaj, żeby podlać pomidory w sobotę."),
        ("cs", "Účet za topení je třeba zaplatit do pátku."),
        ("tr", "Isıtma faturası cumaya kadar ödenmeli."),
        ("ru", "Ключ от подвала висит на крючке."),
    ] {
        fixture.store.put_document(&document(id, "", text)).unwrap();
    }
    for (word, note) in [
        ("pomidorem", "doc:pl#0"),
        ("topením", "doc:cs#0"),
        ("faturayı", "doc:tr#0"),
        ("подвале", "doc:ru#0"),
    ] {
        assert_eq!(fixture.references(word), [note], "{word}");
    }
}
