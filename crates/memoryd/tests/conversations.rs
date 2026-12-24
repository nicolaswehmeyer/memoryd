mod common;

use common::{day, paragraph, store, turn};
use memoryd::{
    Conversation, Document, Error, Item, Object, Observation, Origin, PassageVector, Query,
    SourceKind, Turn,
};
use serde_json::json;

#[test]
fn turns_are_numbered_and_kept_verbatim() {
    let fixture = store();
    let long = format!("  {}", paragraph("migrations", 4000));
    let turns = [
        Turn {
            author: Some("Tess".into()),
            ..turn("user", day(1), "How do we migrate?")
        },
        turn("assistant", day(2), &long),
        turn("tool", day(3), ""),
    ];
    let stored = fixture.store.put_turns("chat", &turns).unwrap();
    let names: Vec<_> = stored.references.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["turn:chat#0", "turn:chat#1", "turn:chat#2"]);

    let Item::Turn(item) = fixture.store.open_item(&stored.references[1]).unwrap() else {
        panic!("not a turn");
    };
    assert_eq!(item.turn.turn, turns[1]);
    assert_eq!(item.before.unwrap().turn, turns[0]);
    assert_eq!(item.after.unwrap().turn, turns[2]);
    assert_eq!(item.source.kind, SourceKind::Conversation);
    assert_eq!((item.source.created, item.source.updated), (day(1), day(3)));

    // A hit in a long turn names the turn and shows the matching piece.
    let hits = fixture.search("migrations");
    let hit = hits
        .iter()
        .find(|hit| hit.reference == stored.references[1]);
    assert!(hit.unwrap().text.len() < long.len());
    assert!(fixture.rows().0 > 3);
}

#[test]
fn a_growing_log_can_be_passed_as_a_whole() {
    let fixture = store();
    let log = [
        turn("user", day(1), "ok"),
        turn("user", day(1), "ok"),
        turn("assistant", day(1), "ok"),
        turn("user", day(2), "next"),
    ];
    let first = fixture.store.put_turns("chat", &log[..2]).unwrap();
    assert_eq!((first.added, first.unchanged), (2, 0));
    let second = fixture.store.put_turns("chat", &log).unwrap();
    assert_eq!((second.added, second.unchanged), (2, 2));
    assert_eq!(second.references[..2], first.references);
    assert_eq!(fixture.store.stats().unwrap().turns, 4);
}

#[test]
fn turns_without_a_time_are_always_new() {
    let fixture = store();
    for _ in 0..2 {
        let stored = fixture
            .store
            .put_turns("chat", &[Turn::new("user", "ok")])
            .unwrap();
        assert_eq!(stored.added, 1);
    }
    assert_eq!(fixture.store.stats().unwrap().turns, 2);
}

#[test]
fn labels_of_a_conversation_can_be_added_later() {
    let fixture = store();
    fixture
        .store
        .put_turns("chat", &[turn("user", day(1), "Shall we?")])
        .unwrap();
    assert!(fixture.search("roadmap").is_empty());
    let labels = Conversation {
        title: Some("Roadmap".into()),
        collection: Some("heron".into()),
        ..Conversation::from("chat")
    };
    fixture.store.put_turns(labels, &[]).unwrap();
    assert_eq!(fixture.references("roadmap"), ["turn:chat#0"]);
    fixture.store.put_turns("chat", &[]).unwrap();
    let source = fixture.store.source("chat").unwrap();
    assert_eq!(source.title.as_deref(), Some("Roadmap"));
    assert_eq!(source.collection.as_deref(), Some("heron"));
    assert_eq!(source.updated, day(1));
}

#[test]
fn deleting_a_conversation_removes_its_turns_and_facts() {
    let fixture = store();
    let stored = fixture
        .store
        .put_turns(
            "chat",
            &[
                turn("user", day(1), "Tess moved to Quillhaven."),
                turn("assistant", day(1), &paragraph("moving", 3000)),
            ],
        )
        .unwrap();
    fixture
        .store
        .observe(&[Observation {
            source: Some(Origin::Item(stored.references[0].clone())),
            ..Observation::new("tess", "lives_in", Object::value("Quillhaven"))
        }])
        .unwrap();
    let deleted = fixture.store.delete_source("chat").unwrap();
    assert_eq!(
        (deleted.turns, deleted.passages, deleted.observations),
        (2, 4, 1)
    );
    assert_eq!(fixture.rows(), (0, 0, 0));
    assert_eq!(fixture.count("SELECT count(*) FROM turns"), 0);
    assert!(fixture.store.link("Tess").unwrap().is_empty());
}

#[test]
fn a_document_id_is_not_a_conversation() {
    let fixture = store();
    fixture
        .store
        .put_document(&memoryd::Document::new("a", "text"))
        .unwrap();
    assert!(matches!(
        fixture.store.put_turns("a", &[Turn::new("user", "hi")]),
        Err(Error::SourceKindMismatch { .. })
    ));
    assert!(matches!(
        fixture.store.put_turns("b", &[Turn::new("", "hi")]),
        Err(Error::InvalidInput { field, .. }) if field == "turn.role"
    ));
    assert!(matches!(fixture.store.source("b"), Err(Error::NotFound(_))));
}

#[test]
fn a_single_turn_can_be_deleted_with_everything_found_in_it() {
    let fixture = store();
    let store = &fixture.store;
    let long = common::paragraph("herons", 3000);
    let turns = [
        turn("user", day(1), "Where is the ferry?"),
        turn("user", day(2), &long),
        turn("assistant", day(3), "At the pier."),
    ];
    let stored = store.put_turns("chat", &turns).unwrap();
    let [first, second, third] = &stored.references[..] else {
        panic!("three turns")
    };
    let fact = Observation::new("Mira", "saw", Object::value("herons")).at(day(2));
    store
        .observe(&[fact.source(Origin::Item(second.clone()))])
        .unwrap();
    let vectors: Vec<_> = store
        .pending_vectors(10)
        .unwrap()
        .into_iter()
        .map(|p| PassageVector::new(p.reference, vec![1.0, 0.0]).part(p.part))
        .collect();
    store.put_vectors("m", &vectors).unwrap();

    let deleted = store.delete_turn(second).unwrap();
    assert_eq!(
        (deleted.turns, deleted.observations, deleted.entities),
        (1, 1, 1)
    );
    assert_eq!(deleted.passages, vectors.len() - 2);
    assert_eq!(deleted.vectors, deleted.passages);
    assert_eq!(fixture.rows(), (2, 2, 2));
    assert!(fixture.search("herons").is_empty());
    assert!(store.open_item(second).is_err() && store.delete_turn(second).is_err());

    // The others keep their references, and the number is not given again, not even at the end.
    assert_eq!(store.turns("chat").unwrap().len(), 2);
    store.delete_turn(third).unwrap();
    assert_eq!(store.source("chat").unwrap().updated, day(1));
    let again = store.put_turns("chat", &turns[2..]).unwrap();
    assert_eq!(again.references[0].to_string(), "turn:chat#3");
    assert!(store.open_item(first).is_ok());

    store
        .put_document(&Document::new("note", "A note."))
        .unwrap();
    let passage = "doc:note#0".parse().unwrap();
    assert!(matches!(
        store.delete_turn(&passage),
        Err(Error::InvalidInput { .. })
    ));
}

#[test]
fn a_turn_keeps_metadata_of_its_own() {
    let fixture = store();
    let store = &fixture.store;
    let call = turn("tool", day(1), "Twelve degrees.").metadata(json!({"call": "c-1"}));
    let plain = turn("user", day(2), "Is that warm?");
    store
        .put_turns("chat", &[call.clone(), plain.clone()])
        .unwrap();
    let turns = store.turns("chat").unwrap();
    assert_eq!(turns[0].turn, call);
    assert_eq!(turns[1].turn, plain);
    // The same turn with other metadata is the same turn. Without any, what is stored stays.
    let changed = store.put_turns("chat", &[call.clone().metadata(json!({"call": "c-2"}))]);
    let changed = changed.unwrap();
    assert_eq!((changed.unchanged, changed.metadata_changed), (1, true));
    let same = store.put_turns("chat", &[turn("tool", day(1), "Twelve degrees.")]);
    assert!(!same.unwrap().metadata_changed);
    assert_eq!(
        store.turns("chat").unwrap()[0].turn.metadata,
        json!({"call": "c-2"})
    );
}

#[test]
fn a_question_about_one_speaker_prefers_what_they_said() {
    let fixture = store();
    let turns = [
        turn("user", day(1), "I painted a sunset in oil for the gallery.").author("Bram"),
        turn(
            "user",
            day(2),
            "I painted the harbour in water colours, which took a while.",
        )
        .author("Mira Lindholm"),
        turn("assistant", day(3), "Somebody painted the harbour before."),
    ];
    fixture.store.put_turns("art", &turns).unwrap();
    let first = |query: &str| {
        let hits = fixture.search(query);
        (hits[0].author.clone(), hits[0].scores.confidence.unwrap())
    };
    let (author, sure) = first("What has Mira painted for the gallery?");
    assert_eq!(author.as_deref(), Some("Mira Lindholm"));
    // Nobody is named, so only the words count.
    let (author, same_words) = first("What was painted for the gallery?");
    assert_eq!(author.as_deref(), Some("Bram"));
    assert!(sure < same_words);

    // The other's turn has more of the words and is less likely the answer all the same.
    let hits = fixture.search("What has Mira painted for the gallery?");
    let by = |name: &str| {
        let hit = hits.iter().find(|hit| hit.author.as_deref() == Some(name));
        hit.unwrap().scores
    };
    assert!(by("Bram").evidence > by("Mira Lindholm").evidence);
    assert!(by("Bram").confidence < by("Mira Lindholm").confidence);
}

#[test]
fn a_search_that_has_to_be_sure_can_come_back_with_nothing() {
    let fixture = store();
    let turns = [turn("user", day(1), "I painted a sunset in oil for the gallery.").author("Bram")];
    fixture.store.put_turns("art", &turns).unwrap();
    let sure = |query: &str| {
        let query = Query::new(query).min_confidence(0.1);
        fixture.store.context(query).unwrap()
    };
    let found = sure("What did Bram paint for the gallery?");
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.confidence, found.hits[0].scores.confidence);
    let nothing = sure("Which gallery did the mayor open in Quillhaven after the flood?");
    assert_eq!((nothing.text.as_str(), nothing.confidence), ("", None));
    let not_a_number = Query::new("x").min_confidence(f64::NAN);
    assert!(fixture.store.search(not_a_number).is_err());
}
