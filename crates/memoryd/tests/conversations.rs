mod common;

use common::{day, paragraph, store, turn};
use memoryd::{Conversation, Error, Item, Object, Observation, Origin, SourceKind, Turn};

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
    assert_eq!(hits[0].reference, stored.references[1]);
    assert!(hits[0].text.len() < long.len());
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
