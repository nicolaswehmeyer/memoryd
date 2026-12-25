//! Search while somebody types.

mod common;

use common::{Fixture, day, document, references, store, store_with, time, turn};
use memoryd::{
    Conversation, Error, Federation, Filter, ItemKind, Language, Mode, Options, Query, Store, Turn,
};
use proptest::prelude::*;

fn typed(text: &str) -> Query {
    Query::new(text).mode(Mode::Typeahead)
}

fn find(fixture: &Fixture, text: &str) -> Vec<String> {
    references(&fixture.store.search(typed(text)).unwrap())
}

fn filled() -> Fixture {
    let fixture = store();
    let s = &fixture.store;
    s.set_typeahead(true).unwrap();
    for (id, title, text, at) in [
        (
            "old",
            "Kitchen",
            "We are happier with the renovated kitchen.",
            1,
        ),
        (
            "new",
            "Diary",
            "The renovation of the bathroom, the kitchen follows.",
            5,
        ),
        ("other", "Kitchenware", "Pots and pans.", 2),
    ] {
        s.put_document(&document(id, title, text).time(day(at)))
            .unwrap();
    }
    let said = turn("user", day(3), "Is the kitchen done?").author("Tomasz");
    s.put_turns(Conversation::new("chat").title("Renovation"), &[said])
        .unwrap();
    fixture
}

#[test]
fn every_word_is_the_start_of_one_and_all_are_needed() {
    let fixture = filled();
    // At every letter of a word, also where its stem has ended already.
    for typed in ["happ", "happie", "happier"] {
        assert_eq!(find(&fixture, typed), ["doc:old#0"], "{typed}");
    }
    assert!(find(&fixture, "happiest").is_empty());
    assert_eq!(
        find(&fixture, "renov kitch"),
        ["doc:new#0", "turn:chat#0", "doc:old#0"]
    );
    assert_eq!(find(&fixture, "bathr kitch"), ["doc:new#0"]);
    assert_eq!(find(&fixture, "toma done"), ["turn:chat#0"]);
    // One letter says nothing yet.
    assert_eq!(find(&fixture, "bathr k"), ["doc:new#0"]);
    for nothing in ["", "k", "\"*()"] {
        assert!(find(&fixture, nothing).is_empty(), "{nothing}");
    }
}

#[test]
fn titles_come_first_then_whole_words_then_what_is_newer() {
    let fixture = filled();
    assert_eq!(
        find(&fixture, "kitchen"),
        ["doc:old#0", "doc:other#0", "doc:new#0", "turn:chat#0"]
    );
    assert_eq!(find(&fixture, "kit")[..2], ["doc:other#0", "doc:old#0"]);
    let hits = fixture.store.search(typed("renov").limit(1)).unwrap();
    assert_eq!(hits[0].title.as_deref(), Some("Renovation"));
}

/// Newer titles that start the same are many, and still not in front of the one that was typed.
#[test]
fn a_whole_title_is_never_hidden_by_longer_ones() {
    let fixture = store();
    let s = &fixture.store;
    s.set_typeahead(true).unwrap();
    let mut notes = vec![
        document("exact", "Harbour", "About the port."),
        document("word", "The harbour fair", "About the fair."),
        document("text", "", "A note on the harbour."),
    ];
    for n in 0..260 {
        let title = format!("Harbourside market {n}");
        notes.push(document(&format!("market{n}"), &title, "Stalls."));
        let title = format!("Harbour log {n}");
        notes.push(document(&format!("log{n}"), &title, "Tides.").collection("logs"));
    }
    s.put_documents(&notes).unwrap();
    for limit in [1, 10, 200, 1000] {
        let hits = s.search(typed("harbour").limit(limit).no_budget()).unwrap();
        assert_eq!(hits[0].reference.to_string(), "doc:exact#0", "{limit}");
    }
    let hits = s.search(typed("harbour").limit(1000).no_budget()).unwrap();
    let ids = references(&hits);
    let place = |id: &str| ids.iter().position(|known| known == id).unwrap();
    assert!(place("doc:word#0") < place("doc:market259#0"));
    assert!(place("doc:text#0") > place("doc:market259#0"));
    // Nor by titles that a filter keeps out.
    let logs = Filter::default().collections(["logs"]);
    let hits = s.search(typed("harbour").filter(logs)).unwrap();
    assert!(
        hits.iter()
            .all(|hit| hit.reference.to_string().starts_with("doc:log"))
    );
    assert!(!hits.is_empty());
}

#[test]
fn a_title_stands_for_its_turns() {
    let fixture = store();
    let s = &fixture.store;
    s.set_typeahead(true).unwrap();
    let texts = ["Who comes?", "The ferry is full.", "I do.", "So do I."];
    let turns: Vec<Turn> = (1..5)
        .map(|n| turn("user", day(n), texts[n as usize - 1]))
        .collect();
    s.put_turns(
        Conversation::new("trip").title("Ferry to the island"),
        &turns,
    )
    .unwrap();
    // Its last turn, and the one that says the word itself.
    assert_eq!(find(&fixture, "ferry"), ["turn:trip#3", "turn:trip#1"]);
    // Words of the title and of a turn together.
    assert_eq!(find(&fixture, "island full"), ["turn:trip#1"]);
    // The last one that the filter lets through.
    let early = Filter::default().before(day(2));
    let hits = s.search(typed("ferry").filter(early)).unwrap();
    assert_eq!(references(&hits), ["turn:trip#0"]);
}

#[test]
fn letters_digits_and_signs_can_be_words() {
    let fixture = store_with(Options::default().languages([Language::English, Language::German]));
    let s = &fixture.store;
    s.set_typeahead(true).unwrap();
    for (id, text) in [
        ("b", "Plan B needs a second key."),
        ("best", "The best plan is a short one."),
        ("cpp", "The parser is written in C++, the tests are not."),
        ("cs", "The editor is written in C#."),
        ("c", "The kernel is written in C."),
        ("seven", "Gate 7 is closed."),
        ("de", "Die Müllabfuhr kommt."),
        ("ascii", "Der Ofen ist fuer die Kueche."),
    ] {
        s.put_document(&document(id, "", text)).unwrap();
    }
    // The letter is not needed while it is the last one, but what has it comes first.
    assert_eq!(find(&fixture, "plan b"), ["doc:b#0", "doc:best#0"]);
    assert_eq!(find(&fixture, "plan b key"), ["doc:b#0"]);
    assert_eq!(find(&fixture, "C++"), ["doc:cpp#0"]);
    assert_eq!(find(&fixture, "written c#"), ["doc:cs#0"]);
    assert_eq!(find(&fixture, "written c").len(), 3);
    assert_eq!(find(&fixture, "gate 7"), ["doc:seven#0"]);
    assert_eq!(find(&fixture, "7"), ["doc:seven#0"]);
    // In a store with German an umlaut can be typed as two letters, and is found where it is written like that.
    for typed in ["muell", "müll", "mull"] {
        assert_eq!(find(&fixture, typed), ["doc:de#0"], "{typed}");
    }
    assert_eq!(find(&fixture, "küche"), ["doc:ascii#0"]);
    assert_eq!(fixture.references("Kueche"), ["doc:ascii#0"]);
    assert_eq!(fixture.references("Küche"), ["doc:ascii#0"]);
}

/// The first words count, and more of them are no error.
#[test]
fn a_long_query_is_searched_too() {
    let fixture = store_with(Options::default().languages([Language::German]));
    let s = &fixture.store;
    s.set_typeahead(true).unwrap();
    let words: Vec<String> = (0..50).map(|n| format!("wort{n}")).collect();
    let title = words[..13].join(" ");
    s.put_document(&document("long", &title, &words.join(" ")))
        .unwrap();
    s.put_document(&document("short", "wort0", "wort1"))
        .unwrap();
    for count in [12, 13, 50] {
        assert_eq!(
            find(&fixture, &words[..count].join(" ")),
            ["doc:long#0"],
            "{count}"
        );
        assert!(find(&fixture, &"ü ".repeat(count)).is_empty(), "{count}");
        assert!(find(&fixture, &"… ".repeat(count)).is_empty(), "{count}");
    }
}

#[test]
fn a_store_without_the_index_is_named() {
    let (first, second) = (filled(), store());
    let stores = Federation::new()
        .store("first", &first.store)
        .store("second", &second.store);
    let error = stores.search(typed("kitchen")).unwrap_err();
    assert!(
        error.to_string().contains("\"second\" has no index"),
        "{error}"
    );
}

#[test]
fn filters_and_limits_apply() {
    let fixture = filled();
    let store = &fixture.store;
    let turns = Filter::default().kinds([ItemKind::Turn]);
    let hits = store.search(typed("kitch").filter(turns)).unwrap();
    assert_eq!(references(&hits), ["turn:chat#0"]);
    let late = Filter::default().after(day(4));
    let hits = store.search(typed("kitch").filter(late)).unwrap();
    assert_eq!(references(&hits), ["doc:new#0"]);
    let more: Vec<Turn> = (6..12)
        .map(|at| turn("user", day(at), "Kitchen again."))
        .collect();
    store.put_turns("chat", &more).unwrap();
    let hits = store.search(typed("again").per_source(1)).unwrap();
    assert_eq!(hits.len(), 1);
}

#[test]
fn the_index_is_there_on_request_only() {
    let fixture = store();
    let store = &fixture.store;
    store
        .put_document(&document("a", "Kiln", "It is hot."))
        .unwrap();
    let error = store.search(typed("kil")).unwrap_err();
    assert!(matches!(error, Error::InvalidInput { field, .. } if field == "query.mode"));
    let tables = "SELECT count(*) FROM sqlite_schema WHERE name LIKE 'typeahead%'";
    assert_eq!(fixture.count(tables), 0);

    for _ in 0..2 {
        store.set_typeahead(true).unwrap();
        assert_eq!(find(&fixture, "kil"), ["doc:a#0"]);
    }
    assert!(store.stats().unwrap().typeahead);
    let mut export = Vec::new();
    store.export(&mut export).unwrap();
    let path = fixture.path().with_file_name("copy.db");
    let copy = Store::import(path, &export[..], Options::default()).unwrap();
    assert_eq!(copy.search(typed("kil")).unwrap().len(), 1);
    // Other modes do not see it.
    assert_eq!(store.search("kiln").unwrap(), copy.search("kiln").unwrap());

    store.set_typeahead(false).unwrap();
    assert_eq!(fixture.count(tables), 0);
    store.put_document(&document("b", "Kiln", "Cold.")).unwrap();
}

#[test]
fn any_script_can_be_typed() {
    let fixture = store();
    fixture.store.set_typeahead(true).unwrap();
    for (id, text) in [
        ("de", "Die Müllabfuhr kommt."),
        ("hi", "हिन्दी में लिखा"),
        ("ja", "東京都の天気"),
        ("ru", "Погода хорошая"),
    ] {
        fixture.store.put_document(&document(id, "", text)).unwrap();
    }
    for (typed, id) in [
        ("mull", "de"),
        ("Müll", "de"),
        ("हिन्", "hi"),
        ("東京", "ja"),
        ("京", "ja"),
        ("пого", "ru"),
    ] {
        assert_eq!(find(&fixture, typed), [format!("doc:{id}#0")], "{typed}");
    }
}

#[test]
fn several_stores_give_one_list() {
    let (first, second) = (filled(), store());
    second.store.set_typeahead(true).unwrap();
    let note = document("x", "", "The kitchen of the ferry.").time(time("2026-02-01T00:00:00Z"));
    second.store.put_document(&note).unwrap();
    let stores = Federation::new()
        .store("first", &first.store)
        .store("second", &second.store);
    let hits = stores.search(typed("kitchen")).unwrap();
    assert_eq!(
        references(&hits),
        [
            "doc:old#0",
            "doc:other#0",
            "doc:x#0",
            "doc:new#0",
            "turn:chat#0"
        ]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever was written, what is typed is found by all of its words, and nothing else is.
    #[test]
    fn the_index_follows_every_write(
        versions in prop::collection::vec(("[a-d ]{0,6}", "([a-d]{1,5} ){1,9}", "[a-d]{1,3}"), 1..6),
        asked in "[a-d]{2,3}( [a-d]{2,3})?",
    ) {
        let fixture = store();
        let s = &fixture.store;
        s.set_typeahead(true).unwrap();
        for (n, (title, text, author)) in versions.iter().enumerate() {
            s.put_document(&document(&format!("d{}", n % 2), title, text)).unwrap();
            let said = turn("user", day(1), text).author(author.clone()).key("k");
            s.put_turns(Conversation::new("t").title(title.clone()), &[said]).unwrap();
            s.put_turns("u", &[turn("user", day(2), text)]).unwrap();
        }
        let first = s.turns("u").unwrap().remove(0).reference;
        s.delete_turn(&first).unwrap();
        s.delete_source("d1").ok();
        let mut found = find(&fixture, &asked);
        found.sort();
        let mut expected = Vec::new();
        let has_all = |words: &str| {
            asked.split(' ').all(|start| words.split_whitespace().any(|word| word.starts_with(start)))
        };
        for source in s.sources(&Filter::default(), 99).unwrap() {
            let title = source.title.unwrap_or_default();
            if source.kind == memoryd::SourceKind::Document {
                let text = s.document(&source.id).unwrap().text;
                if has_all(&format!("{title} {text}")) {
                    expected.push(format!("doc:{}", source.id));
                }
            } else {
                let turns = s.turns(&source.id).unwrap();
                let count = turns.len();
                for (n, stored) in turns.into_iter().enumerate() {
                    let author = stored.turn.author.unwrap_or_default();
                    let own = format!("{author} {}", stored.turn.text);
                    // A title with all the words stands for the turns that do not have them.
                    if has_all(&own)
                        || (has_all(&title) && n + 1 == count)
                        || (!has_all(&title) && has_all(&format!("{title} {own}")))
                    {
                        expected.push(stored.reference.to_string());
                    }
                }
            }
        }
        expected.sort();
        let found: Vec<String> = found
            .into_iter()
            .map(|hit| match hit.strip_prefix("doc:") {
                Some(rest) => format!("doc:{}", rest.split('#').next().unwrap()),
                None => hit,
            })
            .collect();
        prop_assert_eq!(found, expected);
    }
}
