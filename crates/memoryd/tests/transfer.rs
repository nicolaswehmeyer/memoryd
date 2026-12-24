mod common;

use common::{Fixture, day, document, paragraph, store, store_path, turn};
use memoryd::{
    Conversation, Document, Entity, Error, NeighborQuery, Object, Observation, Options, Origin,
    PassageVector, Query, RelationSpec, Stats, Store,
};
use serde_json::json;

/// A store with something of everything, including numbers that were given up.
fn full_store() -> Fixture {
    let fixture = store();
    let s = &fixture.store;
    s.put_document(&document("gone", "Gone", &paragraph("gone", 2000)))
        .unwrap();
    s.delete_source("gone").unwrap();
    let long = format!(
        "# One\n\n{}# Two\n\n{}",
        paragraph("wrens", 600),
        paragraph("owls", 600)
    );
    s.put_document(&Document {
        meta: json!({"tags": ["a", 1, null]}),
        collection: Some("birds".into()),
        ..document("birds", "Birds", &long)
    })
    .unwrap();
    // A second version, so that positions and numbers differ.
    s.put_document(&Document {
        collection: Some("birds".into()),
        ..document(
            "birds",
            "Birds",
            &format!("{}{long}", paragraph("intro", 600)),
        )
    })
    .unwrap();
    let conversation = Conversation {
        title: Some("Chat 🦉".into()),
        ..Conversation::from("chat")
    };
    s.put_turns(
        conversation,
        &[
            turn(
                "user",
                day(2),
                "What about owls?\r\n\ttabs \"quotes\" \\ \u{0}",
            ),
            turn("assistant", day(3), &paragraph("owls", 3000)),
        ],
    )
    .unwrap();
    s.declare_relation(&RelationSpec::state("status")).unwrap();
    s.declare_relation(&RelationSpec::event("met", 12.5))
        .unwrap();
    s.put_entity(&Entity {
        kind: Some("person".into()),
        aliases: vec!["Miri".into()],
        attrs: json!({"a": 1.5}),
        ..Entity::new("mira", "Mira")
    })
    .unwrap();
    let source = Some(Origin::Item("turn:chat#4".parse().unwrap()));
    assert!(s.open_item(&"turn:chat#4".parse().unwrap()).is_ok());
    let fact = |subject: &str, relation: &str, object: Object, at: u32| Observation {
        at: Some(day(at)),
        weight: 0.1 * f64::from(at),
        source: source.clone(),
        ..Observation::new(subject, relation, object)
    };
    s.observe(&[
        fact("mira", "status", Object::value("away"), 5),
        fact("mira", "status", Object::value("here"), 3),
        fact("mira", "met", Object::entity("tess"), 3),
        fact("tess", "met", Object::entity("mh"), 4),
        fact("mh", "met", Object::entity("tess"), 6),
    ])
    .unwrap();
    s.merge("mh", "tess").unwrap();
    s.merge("mira", "mh").unwrap();
    let vectors: Vec<_> = s
        .pending_vectors(3)
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(n, passage)| PassageVector {
            reference: passage.reference,
            part: passage.part,
            vector: vec![0.1, n as f32, -7.3],
        })
        .collect();
    s.put_vectors("toy", &vectors).unwrap();
    fixture
}

fn export(store: &Store) -> Vec<u8> {
    let mut bytes = Vec::new();
    store.export(&mut bytes).unwrap();
    bytes
}

fn import(bytes: &[u8]) -> (tempfile::TempDir, Result<Store, Error>) {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::import(store_path(directory.path()), bytes, Options::default());
    (directory, store)
}

#[test]
fn an_import_gives_an_equal_store() {
    let original = full_store();
    let bytes = export(&original.store);
    let (_directory, copy) = import(&bytes);
    let copy = copy.unwrap();
    assert_eq!(
        String::from_utf8(export(&copy)).unwrap(),
        String::from_utf8(bytes).unwrap()
    );

    let size_apart = |stats: Stats| Stats {
        file_bytes: 0,
        ..stats
    };
    assert_eq!(
        size_apart(copy.stats().unwrap()),
        size_apart(original.store.stats().unwrap())
    );
    let now = Some(day(9));
    for text in ["owls", "Miri", "wrens intro", "tabs quotes"] {
        let query = Query {
            now,
            ..Query::new(text).vector(vec![1.0, 1.0, 1.0])
        };
        let hits = original.store.search(&query).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(copy.search(&query).unwrap(), hits, "{text}");
    }
    let query = NeighborQuery {
        at: now,
        ..NeighborQuery::default()
    };
    assert_eq!(
        copy.neighbors("mira", &query).unwrap(),
        original.store.neighbors("mira", &query).unwrap()
    );

    // The copy goes on where the original stopped.
    for store in [&copy, &original.store] {
        store.unmerge("mh").unwrap();
        store.put_document(&document("new", "New", "New.")).unwrap();
    }
    assert_eq!(export(&copy), export(&original.store));
}

#[test]
fn an_import_needs_an_empty_store() {
    let original = full_store();
    let bytes = export(&original.store);
    let error = Store::import(original.path(), &bytes[..], Options::default()).unwrap_err();
    assert!(matches!(error, Error::NotEmpty(_)));
    assert_eq!(export(&original.store), bytes);
}

#[test]
fn a_damaged_export_leaves_an_empty_store() {
    let text = String::from_utf8(export(&full_store().store)).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let cut = lines[..lines.len() - 1].join("\n");
    let headless = lines[1..].join("\n");
    let mut missing = lines.clone();
    missing.remove(3);
    let mut twice = lines.clone();
    twice.insert(1, lines[1]);
    let garbage = text.replacen("{\"type\":\"turn\"", "{\"type\":\"trun\"", 1);
    let future = text.replacen("\"version\":1", "\"version\":2", 1);
    let after = format!("{text}{}\n", lines[1]);
    for (name, damaged) in [
        ("cut", cut),
        ("headless", headless),
        ("missing", missing.join("\n")),
        ("twice", twice.join("\n")),
        ("garbage", garbage),
        ("future", future),
        ("after", after),
        ("empty", String::new()),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = store_path(directory.path());
        let error = Store::import(&path, damaged.as_bytes(), Options::default()).unwrap_err();
        assert!(matches!(error, Error::Import { .. }), "{name}: {error}");
        let store = Store::open(&path, Options::default()).unwrap();
        assert_eq!(store.stats().unwrap().passages, 0, "{name}");
        assert_eq!(store.stats().unwrap().entities, 0, "{name}");
    }
}
