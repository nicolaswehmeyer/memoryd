mod common;

use common::{day, document, paragraph, store, store_with};
use memoryd::{
    Document, Error, Filter, Item, ItemKind, Object, Observation, Options, Origin, PassageVector,
    Reference, SourceKind, Store, Timestamp,
};
use serde_json::json;

fn long_document() -> Document {
    let text = format!(
        "# Birds\n\n{}# Fish\n\n{}# Trees\n\n{}",
        paragraph("herons", 500),
        paragraph("trout", 500),
        paragraph("alders", 500)
    );
    document("nature", "Field notes", &text)
}

fn text_of(store: &Store, references: &[Reference]) -> String {
    references
        .iter()
        .map(|reference| match store.open_item(reference).unwrap() {
            Item::Document(item) => item.passage.text,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_document_is_kept_byte_for_byte() {
    let fixture = store();
    let document = long_document();
    let stored = fixture.store.put_document(&document).unwrap();
    assert!(stored.created);
    assert_eq!((stored.added, stored.unchanged, stored.removed), (3, 0, 0));
    assert_eq!(text_of(&fixture.store, &stored.references), document.text);
    assert_eq!(fixture.rows(), (3, 3, 0));

    let source = fixture.store.source("nature").unwrap();
    assert_eq!(source.kind, SourceKind::Document);
    assert_eq!((source.created, source.updated), (day(1), day(1)));
}

#[test]
fn storing_the_same_again_changes_nothing() {
    let fixture = store();
    let document = Document {
        time: None,
        meta: json!({"path": "a.md"}),
        ..long_document()
    };
    let first = fixture.store.put_document(&document).unwrap();
    let before = fixture.store.source("nature").unwrap();
    let second = fixture.store.put_document(&document).unwrap();
    assert_eq!((second.added, second.unchanged, second.removed), (0, 3, 0));
    assert!(!second.created);
    assert_eq!(first.references, second.references);
    assert_eq!(fixture.store.source("nature").unwrap(), before);
    assert_eq!(before.meta, json!({"path": "a.md"}));
}

#[test]
fn replacing_keeps_what_did_not_change_and_removes_the_rest() {
    let fixture = store();
    let first = fixture.store.put_document(&long_document()).unwrap();
    let vectors: Vec<_> = first
        .references
        .iter()
        .map(|reference| PassageVector {
            reference: reference.clone(),
            part: 0,
            vector: vec![1.0, 2.0],
        })
        .collect();
    fixture.store.put_vectors("m", &vectors).unwrap();
    for reference in &first.references {
        fixture
            .store
            .observe(&[Observation {
                source: Some(Origin::Item(reference.clone())),
                ..Observation::new(reference.to_string(), "was_read", Object::value("yes"))
            }])
            .unwrap();
    }

    // The middle section is rewritten, and the document moves to the end of a new introduction.
    let old = long_document().text;
    let text = old.replace("trout", "salmon");
    let text = format!("{}{text}", paragraph("the introduction", 500));
    let second = fixture
        .store
        .put_document(&Document {
            text: text.clone(),
            time: Some(day(3)),
            ..long_document()
        })
        .unwrap();
    assert_eq!((second.added, second.unchanged, second.removed), (2, 2, 1));
    assert_eq!(second.observations_removed, 1);
    assert_eq!(text_of(&fixture.store, &second.references), text);
    assert_eq!(second.references[1], first.references[0]);
    assert_eq!(second.references[3], first.references[2]);

    let gone = &first.references[1];
    assert!(matches!(
        fixture.store.open_item(gone),
        Err(Error::NotFound(_))
    ));
    assert_eq!(fixture.rows(), (4, 4, 2));
    assert_eq!(fixture.store.stats().unwrap().observations, 2);
    assert_eq!(fixture.store.stats().unwrap().entities, 2);
    assert!(fixture.search("trout").is_empty());
    assert_eq!(fixture.search("salmon").len(), 1);
    let source = fixture.store.source("nature").unwrap();
    assert_eq!((source.created, source.updated), (day(1), day(3)));
}

#[test]
fn a_new_title_is_found_and_the_old_one_is_not() {
    let fixture = store();
    fixture.store.put_document(&long_document()).unwrap();
    fixture
        .store
        .put_document(&Document {
            title: Some("Swamp diary".into()),
            ..long_document()
        })
        .unwrap();
    assert!(!fixture.search("swamp").is_empty());
    assert!(fixture.search("field").is_empty());
}

#[test]
fn a_document_with_only_a_title_is_found() {
    let fixture = store();
    fixture
        .store
        .put_document(&document("stub", "Quarterly budget", ""))
        .unwrap();
    let hits = fixture.search("budget");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].text, "");
}

#[test]
fn deleting_removes_everything_derived() {
    let fixture = store();
    let stored = fixture.store.put_document(&long_document()).unwrap();
    fixture
        .store
        .put_document(&document("other", "Other", "Something about otters."))
        .unwrap();
    fixture
        .store
        .put_vectors(
            "m",
            &[PassageVector {
                reference: stored.references[0].clone(),
                part: 0,
                vector: vec![1.0],
            }],
        )
        .unwrap();
    fixture
        .store
        .observe(&[
            Observation {
                source: Some(Origin::Item(stored.references[0].clone())),
                ..Observation::new("heron", "eats", Object::entity("frog"))
            },
            Observation {
                source: Some(Origin::Source("nature".into())),
                ..Observation::new("heron", "eats", Object::entity("trout"))
            },
        ])
        .unwrap();

    let deleted = fixture.store.delete_source("nature").unwrap();
    assert_eq!(
        (
            deleted.passages,
            deleted.turns,
            deleted.vectors,
            deleted.observations,
            deleted.entities
        ),
        (3, 0, 1, 2, 3)
    );
    assert!(deleted.purged);
    assert_eq!(fixture.rows(), (1, 1, 0));
    let stats = fixture.store.stats().unwrap();
    assert_eq!((stats.entities, stats.observations, stats.edges), (0, 0, 0));
    assert!(fixture.search("herons").is_empty());
    assert!(matches!(
        fixture.store.delete_source("nature"),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn deleted_text_is_in_none_of_the_files() {
    let fixture = store();
    for n in 0..50 {
        fixture
            .store
            .put_document(&document(
                &format!("filler-{n}"),
                "Filler",
                &paragraph("weather", 700),
            ))
            .unwrap();
    }
    let secret = "xylophonequartz";
    let document = Document {
        meta: json!({ "note": secret }),
        ..document(&format!("doc-{secret}"), secret, &paragraph(secret, 3000))
    };
    fixture.store.put_document(&document).unwrap();
    fixture
        .store
        .observe(&[Observation {
            source: Some(Origin::Source(document.id.clone())),
            ..Observation::new(secret, secret, Object::value(secret))
        }])
        .unwrap();
    assert!(!fixture.search(secret).is_empty());
    assert!(fixture.store.delete_source(&document.id).unwrap().purged);

    let mut files = 0;
    for entry in std::fs::read_dir(fixture.path().parent().unwrap()).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        // The index stores the shared start of neighbouring words only once, so look for a part of the word too.
        for needle in [secret, &secret[4..]] {
            let found = bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes());
            assert!(!found, "{needle:?} is still in {path:?}");
        }
        files += 1;
    }
    assert!(files >= 1);
}

#[test]
fn a_reference_never_names_another_item() {
    let fixture = store();
    let first = fixture
        .store
        .put_document(&document("a", "A", "First version."))
        .unwrap();
    fixture.store.delete_source("a").unwrap();
    let second = fixture
        .store
        .put_document(&document("a", "A", "Second version."))
        .unwrap();
    assert_ne!(first.references, second.references);
    assert!(matches!(
        fixture.store.open_item(&first.references[0]),
        Err(Error::NotFound(_))
    ));
    // The kind is part of the name.
    let turn = "turn:a#1".parse().unwrap();
    assert!(matches!(
        fixture.store.open_item(&turn),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn neighbours_come_with_a_passage() {
    let fixture = store();
    let stored = fixture.store.put_document(&long_document()).unwrap();
    let Item::Document(item) = fixture.store.open_item(&stored.references[1]).unwrap() else {
        panic!("not a document");
    };
    assert_eq!(item.source.id, "nature");
    assert_eq!(item.passage.heading.as_deref(), Some("Fish"));
    assert_eq!(item.before.unwrap().reference, stored.references[0]);
    assert_eq!(item.after.unwrap().reference, stored.references[2]);
    let Item::Document(first) = fixture.store.open_item(&stored.references[0]).unwrap() else {
        panic!("not a document");
    };
    assert_eq!(first.before, None);
}

#[test]
fn sources_are_listed_by_time_and_filter() {
    let fixture = store();
    for (id, collection, at) in [("a", "x", 1), ("b", "y", 3), ("c", "x", 2)] {
        fixture
            .store
            .put_document(&Document {
                collection: Some(collection.into()),
                time: Some(day(at)),
                ..Document::new(id, "text")
            })
            .unwrap();
    }
    fixture.store.put_turns("chat", &[]).unwrap();
    let list = |filter: Filter, limit| -> Vec<String> {
        let sources = fixture.store.sources(&filter, limit).unwrap();
        sources.into_iter().map(|source| source.id).collect()
    };
    assert_eq!(list(Filter::default(), 10), ["chat", "b", "c", "a"]);
    assert_eq!(list(Filter::default(), 2), ["chat", "b"]);
    let documents = Filter {
        kinds: vec![ItemKind::Document],
        collections: vec!["x".into()],
        ..Filter::default()
    };
    assert_eq!(list(documents, 10), ["c", "a"]);
    let window = Filter {
        after: Some(day(2)),
        before: Some(day(3)),
        ..Filter::default()
    };
    assert_eq!(list(window, 10), ["c"]);
}

#[test]
fn bad_input_is_an_error_and_writes_nothing() {
    let fixture = store();
    let long = "x".repeat(2000);
    for id in ["", "  ", "a\nb", "a\0b", &long] {
        let error = fixture
            .store
            .put_document(&Document::new(id, "text"))
            .unwrap_err();
        assert!(matches!(error, Error::InvalidInput { field: "id", .. }));
    }
    fixture.store.put_turns("chat", &[]).unwrap();
    assert!(matches!(
        fixture.store.put_document(&Document::new("chat", "text")),
        Err(Error::SourceKindMismatch { .. })
    ));
    assert_eq!(fixture.store.stats().unwrap().documents, 0);
}

#[test]
fn only_files_of_ours_are_opened() {
    let directory = tempfile::tempdir().unwrap();
    let text = directory.path().join("notes.txt");
    std::fs::write(&text, "This is just a text file. ".repeat(100)).unwrap();
    let foreign = directory.path().join("foreign.db");
    rusqlite::Connection::open(&foreign)
        .unwrap()
        .execute_batch("CREATE TABLE meta (key TEXT, value TEXT)")
        .unwrap();
    for path in [&text, &foreign] {
        let before = std::fs::read(path).unwrap();
        let error = Store::open(path, Options::default()).unwrap_err();
        assert!(matches!(error, Error::NotAStore(_)), "{error}");
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
    for path in ["", ":memory:"] {
        assert!(Store::open(path, Options::default()).is_err());
    }
    let missing = directory.path().join("no/such/directory/memory.db");
    assert!(matches!(
        Store::open(missing, Options::default()),
        Err(Error::Storage(_))
    ));
}

#[test]
fn secrets_are_replaced_before_they_are_stored() {
    let key = format!("sk-{}", "a1B2".repeat(8));
    let secret = Document {
        title: Some(format!("Key {key}")),
        meta: json!({"env": [key]}),
        ..Document::new("setup", format!("The key is {key}, keep it safe."))
    };
    let fixture = store();
    let stored = fixture.store.put_document(&secret).unwrap();
    assert_eq!(stored.redacted, 3);
    let hits = fixture.search("key safe");
    assert_eq!(hits[0].text, "The key is [redacted:key], keep it safe.");
    assert_eq!(hits[0].title.as_deref(), Some("Key [redacted:key]"));
    let source = fixture.store.source("setup").unwrap();
    assert_eq!(source.meta, json!({"env": ["[redacted:key]"]}));

    let open = store_with(Options {
        redaction: memoryd::Redaction::Off,
        ..Options::default()
    });
    assert_eq!(open.store.put_document(&secret).unwrap().redacted, 0);
    assert!(open.search("key safe")[0].text.contains(&key));

    let custom = store_with(Options::with_redactor(|text: &str| {
        text.replace("Heron", "[project]")
    }));
    custom
        .store
        .put_document(&Document::new("a", "Heron ships in May."))
        .unwrap();
    assert_eq!(custom.search("ships")[0].text, "[project] ships in May.");
    assert!(custom.search("heron").is_empty());
}

#[test]
fn times_default_to_now() {
    let fixture = store();
    let before = Timestamp::now();
    fixture
        .store
        .put_document(&Document::new("a", "text"))
        .unwrap();
    let updated = fixture.store.source("a").unwrap().updated;
    assert!(before <= updated && updated <= Timestamp::now());
}
