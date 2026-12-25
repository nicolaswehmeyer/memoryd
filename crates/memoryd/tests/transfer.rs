mod common;

use common::{Fixture, day, document, paragraph, store, store_path, turn};
use memoryd::{
    Conversation, Document, Entity, Error, Hint, Language, NeighborQuery, Object, Observation,
    Options, Origin, PassageVector, Query, RelationSpec, Stats, Store,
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
        metadata: json!({"tags": ["a", 1, null]}),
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
    let last = s.turns("chat").unwrap().pop().unwrap().reference;
    let source = Some(Origin::Item(last));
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

    let size_apart = |mut stats: Stats| {
        stats.file_bytes = 0;
        stats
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
    let future = text.replacen("\"version\":4", "\"version\":5", 1);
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
        // Nothing is left behind, not even an empty store.
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
        // An empty store that was there before stays empty.
        let store = Store::open(&path, Options::default()).unwrap();
        assert!(Store::import(&path, damaged.as_bytes(), Options::default()).is_err());
        assert_eq!(store.stats().unwrap().passages, 0, "{name}");
        assert_eq!(store.stats().unwrap().entities, 0, "{name}");
    }
}

/// A store with one record of every kind and every variant of its fields.
fn small_store() -> Fixture {
    let fixture = store();
    let s = &fixture.store;
    let note = document("note", "Note", "The heron nests in March.")
        .collection("birds")
        .metadata(json!({"tags": ["a", 1]}));
    let reference = s.put_document(&note).unwrap().references.remove(0);
    let turns = [
        turn("user", day(2), "Where does it nest?").author("Mira"),
        turn("assistant", day(3), "By the weir.")
            .metadata(json!({"model": "m-1"}))
            .key("m-17"),
    ];
    s.put_turns("chat", &turns).unwrap();
    s.put_hints(&[
        Hint::new(Origin::Item(reference.clone()), "breeding season, spring"),
        Hint::new(Origin::Source("note".into()), "birds"),
    ])
    .unwrap();
    s.declare_relation(&RelationSpec::state("nests_in"))
        .unwrap();
    s.declare_relation(&RelationSpec::event("seen", 12.5))
        .unwrap();
    let mira = Entity::new("mira", "Mira")
        .kind("person")
        .aliases(["Miri"])
        .attrs(json!({"a": 1.5}));
    s.put_entity(&mira).unwrap();
    s.observe(&[
        Observation::new("heron", "nests_in", Object::value("the weir"))
            .at(day(3))
            .weight(0.5)
            .source(Origin::Item(reference.clone())),
        Observation::new("mira", "seen", Object::entity("heron"))
            .at(day(4))
            .source(Origin::Source("chat".into())),
        Observation::new("miri", "seen", Object::entity("heron")).at(day(5)),
    ])
    .unwrap();
    s.merge("mira", "miri").unwrap();
    s.put_vectors("toy", &[PassageVector::new(reference, vec![0.6, 0.8])])
        .unwrap();
    s.set_min_similarity(Some(0.7)).unwrap();
    fixture
}

/// The files must never change: exports of released versions have these formats. A new format gets a new version number,
/// another file, and an import that still reads the older ones.
#[test]
fn version_1_of_the_format_is_still_read() {
    let golden = include_str!("../../../tests/fixtures/export/version-1.jsonl");
    let (_directory, store) = import(golden.as_bytes());
    let store = store.unwrap();
    let note = store.document("note").unwrap();
    assert_eq!(note.metadata, json!({"tags": ["a", 1]}));
    // Everything else is the same as in the current version.
    let current = small_store().store;
    let turns = |store: &Store| store.turns("chat").unwrap();
    assert_eq!(turns(&store)[0], turns(&current)[0]);
    assert_eq!(
        store.history("heron", "nests_in").unwrap(),
        current.history("heron", "nests_in").unwrap()
    );
}

#[test]
fn version_2_of_the_format_is_still_read() {
    let golden = include_str!("../../../tests/fixtures/export/version-2.jsonl");
    let (_directory, store) = import(golden.as_bytes());
    let store = store.unwrap();
    let current = small_store().store;
    assert_eq!(
        store.document("note").unwrap(),
        current.document("note").unwrap()
    );
    let mut turns = current.turns("chat").unwrap();
    turns[1].turn.key = None;
    assert_eq!(store.turns("chat").unwrap(), turns);
    assert_eq!(store.stats().unwrap().hints, 0);
}

/// English was the default then, and nobody had chosen it.
#[test]
fn version_3_of_the_format_is_still_read() {
    let golden = include_str!("../../../tests/fixtures/export/version-3.jsonl");
    let (_directory, store) = import(golden.as_bytes());
    assert_eq!(export(&store.unwrap()), export(&small_store().store));
    let german = golden.replacen(r#""languages":["en"]"#, r#""languages":["de","en"]"#, 1);
    let (_directory, store) = import(german.as_bytes());
    assert_eq!(
        store.unwrap().languages().unwrap(),
        [Language::German, Language::English]
    );
}

#[test]
fn version_4_of_the_format_is_written_and_read_as_ever() {
    let golden = include_str!("../../../tests/fixtures/export/version-4.jsonl");
    let written = String::from_utf8(export(&small_store().store)).unwrap();
    assert_eq!(written, golden);
    let (_directory, store) = import(golden.as_bytes());
    let store = store.unwrap();
    assert_eq!(String::from_utf8(export(&store)).unwrap(), golden);
    // The author is part of the index, also after an import.
    let hits = store.search(Query::new("Mira nest")).unwrap();
    assert_eq!(hits[0].reference.to_string(), "turn:chat#0");
    let hits = store.search("breeding season").unwrap();
    assert_eq!(hits[0].reference.to_string(), "doc:note#0");
}

#[test]
fn an_older_store_is_left_alone_when_it_must_not_be_upgraded() {
    let directory = tempfile::tempdir().unwrap();
    let path = store_path(directory.path());
    let old = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/stores/0.1.0.store"
    );
    std::fs::copy(old, &path).unwrap();
    let careful = || Options::default().upgrade(false);
    let error = Store::open(&path, careful()).unwrap_err();
    assert!(
        matches!(error, Error::NeedsUpgrade { found: 3, supported } if supported > 3),
        "{error}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(old).unwrap());
    Store::open(&path, Options::default())
        .unwrap()
        .close()
        .unwrap();
    let store = Store::open(&path, careful()).unwrap();
    assert!(!store.search("dishwasher hose").unwrap().is_empty());
    store.close().unwrap();

    // The index of another analysis has to be built again, which is a change too.
    let database = rusqlite::Connection::open(&path).unwrap();
    database
        .execute("UPDATE meta SET value = 'other' WHERE key = 'analysis'", [])
        .unwrap();
    database.close().unwrap();
    let error = Store::open(&path, careful()).unwrap_err();
    assert!(matches!(error, Error::NeedsUpgrade { found, supported } if found == supported));
}

/// `0.2.1.store` was written by the command line tool of that version, which took everything for English.
#[test]
fn a_store_of_version_0_2_1_learns_its_languages() {
    let directory = tempfile::tempdir().unwrap();
    let path = store_path(directory.path());
    let old = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/stores/0.2.1.store"
    );
    std::fs::copy(old, &path).unwrap();
    let store = Store::open(&path, Options::default()).unwrap();
    assert_eq!(store.languages().unwrap(), [Language::Automatic]);
    let detected: Vec<_> = store
        .stats()
        .unwrap()
        .detected
        .iter()
        .map(|detected| (detected.language, detected.passages))
        .collect();
    assert_eq!(
        detected,
        [
            (Some(Language::German), 2),
            (Some(Language::English), 1),
            (Some(Language::Spanish), 1)
        ]
    );
    for (question, note) in [
        ("Vertrag für die Miete", "doc:mietvertrag#0"),
        ("Umzug", "doc:mietvertrag#0"),
        ("la llave", "doc:llaves#0"),
        ("retrying payments", "doc:retry#0"),
    ] {
        let hits = store.search(question).unwrap();
        assert_eq!(hits[0].reference.to_string(), note, "{question}");
    }
}

/// `0.1.0.store` was written by the command line tool of that version.
#[test]
fn a_store_of_version_0_1_is_upgraded_with_all_it_has() {
    let directory = tempfile::tempdir().unwrap();
    let path = store_path(directory.path());
    let old = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/stores/0.1.0.store"
    );
    std::fs::copy(old, &path).unwrap();
    let store = Store::open(&path, Options::default()).unwrap();
    let current = small_store().store;
    assert_eq!(
        store.document("note").unwrap(),
        current.document("note").unwrap()
    );
    assert_eq!(
        store.history("heron", "nests_in").unwrap(),
        current.history("heron", "nests_in").unwrap()
    );
    let stats = store.stats().unwrap();
    assert_eq!((stats.passages, stats.vectors, stats.hints), (11, 1, 0));
    let hits = store.search("dishwasher hose").unwrap();
    assert_eq!(hits[0].reference.to_string(), "turn:leak#1");

    // What is new works with what is old. The number of the deleted conversation is not given again.
    let long = &store.turns("long").unwrap()[0].reference;
    assert_eq!(long.to_string(), "turn:long#1");
    store
        .put_hints(&[Hint::new(Origin::Item(long.clone()), "quay")])
        .unwrap();
    assert_eq!(&store.search("quay").unwrap()[0].reference, long);
    let known = store.turns("leak").unwrap().remove(0).turn.key("a");
    assert_eq!(store.put_turns("leak", &[known]).unwrap().unchanged, 1);
    assert_eq!(
        store.turn("leak", "a").unwrap().reference.to_string(),
        "turn:leak#0"
    );
    let (_directory, copy) = import(&export(&store));
    assert_eq!(export(&copy.unwrap()), export(&store));
}

#[test]
fn numbers_come_back_exactly() {
    let fixture = store();
    let mut state = 1_u64;
    let facts: Vec<_> = (0..2000)
        .map(|n| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let weight = (state >> 11) as f64 / 1e13;
            Observation::new("a", "is", Object::value(format!("v{n}")))
                .at(day(1))
                .weight(weight + 0.1)
        })
        .collect();
    fixture.store.observe(&facts).unwrap();
    let bytes = export(&fixture.store);
    let (_directory, copy) = import(&bytes);
    assert!(export(&copy.unwrap()) == bytes);
}

#[test]
fn an_export_is_written_in_large_pieces() {
    #[derive(Default)]
    struct Count {
        calls: usize,
        bytes: usize,
    }
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            self.bytes += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let fixture = store();
    let documents: Vec<_> = (0..300)
        .map(|n| document(&format!("d{n}"), "", &paragraph("wrens", 800)))
        .collect();
    fixture.store.put_documents(&documents).unwrap();
    let mut count = Count::default();
    fixture.store.export(&mut count).unwrap();
    assert!(count.bytes > 200_000);
    assert!(count.calls <= count.bytes / 32_000, "{} calls", count.calls);
}

/// Without a limit a file without line breaks would be read into memory as a whole.
#[test]
fn an_endless_line_is_refused() {
    let endless = std::io::BufReader::new(std::io::repeat(b'x'));
    let directory = tempfile::tempdir().unwrap();
    let path = store_path(directory.path());
    let error = Store::import(path, endless, Options::default()).unwrap_err();
    assert!(matches!(error, Error::Import { line: 1, .. }), "{error}");
}
