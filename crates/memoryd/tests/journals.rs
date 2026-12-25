//! Logs that are kept elsewhere and stored again: turns with an id of the caller, and logs that were rewritten.

mod common;

use common::{Fixture, day, document, paragraph, store, turn};
use memoryd::{
    Error, Hint, Missing, Object, Observation, Origin, PassageVector, Query, Reference, Stored,
    Turn,
};
use proptest::prelude::*;
use serde_json::json;

fn said(key: &str, text: &str) -> Turn {
    Turn::new("user", text).key(key)
}

fn numbers(stored: &Stored) -> Vec<u32> {
    let number = |reference: &Reference| match reference {
        Reference::Turn { n, .. } => *n,
        _ => panic!("{reference} is no turn"),
    };
    stored.references.iter().map(number).collect()
}

fn texts(fixture: &Fixture, id: &str) -> Vec<String> {
    let turns = fixture.store.turns(id).unwrap().into_iter();
    turns.map(|stored| stored.turn.text).collect()
}

#[test]
fn a_turn_is_found_by_the_id_of_the_caller() {
    let fixture = store();
    let store = &fixture.store;
    // The same id can be in two conversations.
    store
        .put_turns("a", &[said("m-1", "The kiln is hot.")])
        .unwrap();
    store
        .put_turns("b", &[said("m-1", "The barn is red.")])
        .unwrap();
    let found = store.turn("b", "m-1").unwrap();
    assert_eq!(found.reference.to_string(), "turn:b#0");
    assert_eq!(found.turn.text, "The barn is red.");
    assert_eq!(fixture.search("kiln")[0].key.as_deref(), Some("m-1"));

    let error = store.turn("b", "m-2").unwrap_err();
    assert!(
        matches!(error, Error::NotFound(Missing::Key { .. })),
        "{error}"
    );
    let error = store.turn("c", "m-1").unwrap_err();
    assert!(matches!(error, Error::NotFound(Missing::Source(_))));
    for wrong in [
        [said("x", "one"), said("x", "two")].as_slice(),
        &[said("", "one")],
    ] {
        let error = store.put_turns("b", wrong).unwrap_err();
        assert!(matches!(error, Error::InvalidInput { field, .. } if field == "turn.key"));
    }
}

#[test]
fn a_known_turn_is_replaced_in_its_place() {
    let fixture = store();
    let store = &fixture.store;
    let first = [
        said("1", "The ferry leaves at nine.").time(day(2)),
        said("2", "Noted.").metadata(json!({"model": "m"})),
    ];
    let before = store.put_turns("trip", &first).unwrap();
    assert_eq!(store.put_turns("trip", &first).unwrap().unchanged, 2);

    let ferry = before.references[0].clone();
    let fact = Observation::new("ferry", "leaves", Object::value("nine"));
    store
        .observe(&[fact.source(Origin::Item(ferry.clone()))])
        .unwrap();
    store
        .put_hints(&[Hint::new(Origin::Item(ferry.clone()), "departure")])
        .unwrap();
    store
        .put_vectors("toy", &[PassageVector::new(ferry.clone(), vec![1.0, 0.0])])
        .unwrap();

    let edited = said("1", "The ferry leaves at ten.").author("Mira");
    let stored = store.put_turns("trip", &[edited]).unwrap();
    assert_eq!((stored.added, stored.changed, stored.unchanged), (0, 1, 0));
    assert_eq!(stored.references, std::slice::from_ref(&ferry));
    // What was said about the old words went with them.
    assert_eq!(stored.observations_removed, 1);
    assert_eq!(store.stats().unwrap().hints, 0);
    assert_eq!(store.pending_vectors(9).unwrap().len(), 2);
    assert!(fixture.search("nine").is_empty());
    let found = store.turn("trip", "1").unwrap().turn;
    assert_eq!(
        (found.time, found.author.as_deref()),
        (Some(day(2)), Some("Mira"))
    );
    // The turns beside it still are.
    assert_eq!(
        texts(&fixture, "trip"),
        ["The ferry leaves at ten.", "Noted."]
    );
    assert_eq!(store.turn("trip", "2").unwrap().turn.metadata["model"], "m");
}

#[test]
fn another_author_leaves_what_was_found_in_the_text() {
    let fixture = store();
    let store = &fixture.store;
    let reference = store
        .put_turns("trip", &[said("1", "I sold the boat.").author("Olin")])
        .unwrap()
        .references
        .remove(0);
    let origin = Origin::Item(reference.clone());
    store.put_hints(&[Hint::new(origin, "vessel")]).unwrap();
    store
        .put_vectors("toy", &[PassageVector::new(reference, vec![1.0, 0.0])])
        .unwrap();
    let edited = said("1", "I sold the boat.").author("Bram");
    assert_eq!(store.put_turns("trip", &[edited]).unwrap().changed, 1);
    assert_eq!(fixture.search("vessel").len(), 1);
    assert_eq!(fixture.search("Bram boat").len(), 1);
    // The author is in front of what is embedded.
    assert_eq!(store.stats().unwrap().vectors, 1);
    let pending = store.pending_vectors(9).unwrap();
    assert_eq!(pending[0].text_to_embed(), "Bram: I sold the boat.");
}

#[test]
fn a_log_without_ids_can_get_them_later() {
    let fixture = store();
    let store = &fixture.store;
    let log = [turn("user", day(2), "ok"), turn("user", day(2), "ok")];
    store.put_turns("log", &log).unwrap();
    let named = [log[0].clone().key("a"), log[1].clone().key("b")];
    let stored = store.put_turns("log", &named).unwrap();
    assert_eq!((stored.unchanged, numbers(&stored)), (2, vec![0, 1]));
    assert_eq!(
        store.turn("log", "b").unwrap().reference.to_string(),
        "turn:log#1"
    );
    // The same words at the same time under a third id are a third turn.
    let third = store.put_turns("log", &[log[0].clone().key("c")]).unwrap();
    assert_eq!(numbers(&third), [2]);
}

#[test]
fn a_rewritten_log_keeps_what_it_still_has() {
    let fixture = store();
    let store = &fixture.store;
    store
        .put_document(&document("note", "", "Unrelated."))
        .unwrap();
    let log = |lines: &[(u32, &str)]| -> Vec<Turn> {
        let turns = lines.iter();
        turns
            .map(|(at, text)| turn("user", day(*at), text))
            .collect()
    };
    let long = paragraph("tides", 3000);
    let first = log(&[(1, "one"), (2, &long), (3, "three"), (4, "four")]);
    store.put_turns("log", &first).unwrap();

    // Shortened, as when a journal is compacted.
    let stored = store
        .replace_turns("log", &log(&[(2, &long), (4, "four"), (5, "five")]))
        .unwrap();
    assert_eq!(numbers(&stored), [1, 3, 4]);
    assert_eq!((stored.added, stored.unchanged, stored.removed), (1, 2, 2));
    let source = store.source("log").unwrap();
    assert_eq!((source.created, source.updated), (day(2), day(5)));
    assert!(fixture.search("three").is_empty());

    // Something new in the middle: the order of the numbers stays that of the turns.
    let stored = store
        .replace_turns(
            "log",
            &log(&[(2, &long), (3, "new"), (4, "four"), (5, "five")]),
        )
        .unwrap();
    assert_eq!(numbers(&stored), [1, 5, 6, 7]);
    assert_eq!((stored.unchanged, stored.added, stored.removed), (1, 3, 2));
    assert_eq!(texts(&fixture, "log")[1..], ["new", "four", "five"]);

    let stored = store.replace_turns("log", &[]).unwrap();
    assert_eq!(stored.removed, 4);
    assert!(texts(&fixture, "log").is_empty());
    assert_eq!(store.source("log").unwrap().updated, day(5));
}

#[test]
fn metadata_comes_with_a_hit_on_request() {
    let fixture = store();
    let store = &fixture.store;
    let note = document("note", "", "The heron nests in March.").metadata(json!({"path": "a.md"}));
    store.put_document(&note).unwrap();
    let turns = [turn("user", day(2), "A heron!").metadata(json!({"message": 7}))];
    let chat = memoryd::Conversation::new("chat").metadata(json!({"channel": "birds"}));
    store.put_turns(chat, &turns).unwrap();
    let hits = store.search(Query::new("heron").metadata(true)).unwrap();
    assert_eq!(hits.len(), 2);
    for hit in &hits {
        let expected = match hit.source.as_deref() {
            Some("note") => (json!({"path": "a.md"}), json!(null)),
            _ => (json!({"channel": "birds"}), json!({"message": 7})),
        };
        assert_eq!(
            (hit.source_metadata.clone(), hit.turn_metadata.clone()),
            expected
        );
    }
    let plain = store.search("heron").unwrap();
    assert!(
        plain
            .iter()
            .all(|hit| hit.source_metadata.is_null() && hit.turn_metadata.is_null())
    );
    assert!(!serde_json::to_string(&plain).unwrap().contains("metadata"));
}

/// Turns out of a few texts, some with an id, so that the same things come back in another order.
fn logs() -> impl Strategy<Value = Vec<Vec<Turn>>> {
    let turn = (0..4_u32, 0..3_usize, prop::option::of(0..6_u32)).prop_map(|(at, text, key)| {
        let text = ["ok", "The heron nests.", ""][text];
        let turn = turn("user", day(at + 1), text);
        match key {
            Some(key) => turn.key(key.to_string()),
            None => turn,
        }
    });
    let distinct = |mut turns: Vec<Turn>| {
        let mut keys = std::collections::HashSet::new();
        turns.retain(|turn| turn.key.is_none() || keys.insert(turn.key.clone()));
        turns
    };
    prop::collection::vec(prop::collection::vec(turn, 0..8).prop_map(distinct), 1..5)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever was stored before, the conversation is the one given, in its order, and nothing else is left.
    #[test]
    fn a_replaced_conversation_is_the_given_one(versions in logs()) {
        let fixture = store();
        for given in versions {
            let stored = fixture.store.replace_turns("log", &given).unwrap();
            prop_assert_eq!(stored.added + stored.changed + stored.unchanged, given.len());
            prop_assert!(numbers(&stored).is_sorted_by(|a, b| a < b));
            let kept = fixture.store.turns("log").unwrap();
            let references: Vec<_> = kept.iter().map(|turn| turn.reference.clone()).collect();
            prop_assert_eq!(&references, &stored.references);
            for (kept, given) in kept.iter().zip(&given) {
                prop_assert_eq!(&kept.turn.text, &given.text);
                prop_assert_eq!(kept.turn.time, given.time);
                if given.key.is_some() {
                    prop_assert_eq!(&kept.turn.key, &given.key);
                }
            }
            let again = fixture.store.replace_turns("log", &given).unwrap();
            prop_assert_eq!((again.unchanged, again.removed), (given.len(), 0));
            prop_assert_eq!(fixture.rows().0, given.len() as i64);
        }
    }
}
