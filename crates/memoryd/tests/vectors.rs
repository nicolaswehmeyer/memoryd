mod common;

use common::{document, paragraph, store, turn};
use memoryd::{Channels, Document, Error, PassageVector, Query};

fn vector(reference: &str, part: u32, vector: &[f32]) -> PassageVector {
    PassageVector {
        reference: reference.parse().unwrap(),
        part,
        vector: vector.to_vec(),
    }
}

#[test]
fn every_piece_of_a_long_turn_gets_its_own_vector() {
    let fixture = store();
    let long = paragraph("tides", 3000);
    fixture
        .store
        .put_turns("chat", &[turn("user", common::day(1), &long)])
        .unwrap();
    let pending = fixture.store.pending_vectors(100).unwrap();
    assert!(pending.len() > 2);
    let parts: Vec<_> = pending.iter().map(|passage| passage.part).collect();
    assert_eq!(parts, (0..pending.len() as u32).collect::<Vec<_>>());
    let text: String = pending
        .iter()
        .map(|passage| passage.text.as_str())
        .collect();
    assert_eq!(text, long);
    fixture
        .store
        .put_vectors("m", &[vector("turn:chat#0", 1, &[1.0, 0.0])])
        .unwrap();
    assert_eq!(
        fixture.store.pending_vectors(100).unwrap().len(),
        pending.len() - 1
    );
    assert_eq!(fixture.store.pending_vectors(1).unwrap().len(), 1);
}

#[test]
fn a_store_has_one_model() {
    let fixture = store();
    fixture.store.put_document(&document("a", "", "a")).unwrap();
    let put = |model: &str, vectors: &[PassageVector]| fixture.store.put_vectors(model, vectors);
    put("m", &[]).unwrap();
    assert_eq!(fixture.store.stats().unwrap().vector_model, None);
    put("m", &[vector("doc:a#0", 0, &[1.0, 1.0])]).unwrap();
    assert!(matches!(
        put("n", &[vector("doc:a#0", 0, &[1.0, 1.0])]),
        Err(Error::ModelMismatch { .. })
    ));
    assert!(matches!(
        put("m", &[vector("doc:a#0", 0, &[1.0])]),
        Err(Error::DimensionMismatch { .. })
    ));
    for bad in [&[0.0, 0.0], &[f32::NAN, 1.0]] {
        assert!(matches!(
            put("m", &[vector("doc:a#0", 0, bad)]),
            Err(Error::InvalidInput { .. })
        ));
    }
    for missing in [
        vector("doc:a#7", 0, &[1.0, 1.0]),
        vector("doc:a#0", 3, &[1.0, 1.0]),
    ] {
        assert!(matches!(put("m", &[missing]), Err(Error::NotFound(_))));
    }
    assert_eq!(fixture.store.clear_vectors().unwrap(), 1);
    put("n", &[vector("doc:a#0", 0, &[1.0, 1.0, 1.0])]).unwrap();
    assert_eq!(fixture.store.stats().unwrap().vector_dimension, Some(3));
}

/// The cache must follow additions, replacements and removals, also those of another handle on the same file.
#[test]
fn search_follows_every_change() {
    let fixture = store();
    let other = memoryd::Store::open(fixture.path(), memoryd::Options::default()).unwrap();
    let nearest = |direction: [f32; 2]| -> Option<String> {
        let query = Query {
            channels: Channels {
                dense: true,
                ..Channels::NONE
            },
            min_similarity: Some(0.9),
            ..Query::new("").vector(direction.to_vec())
        };
        let hits = fixture.store.search(&query).unwrap();
        hits.first().map(|hit| hit.reference.to_string())
    };
    for id in ["a", "b"] {
        other.put_document(&Document::new(id, id)).unwrap();
    }
    other
        .put_vectors("m", &[vector("doc:a#0", 0, &[1.0, 0.0])])
        .unwrap();
    assert_eq!(nearest([1.0, 0.0]).as_deref(), Some("doc:a#0"));
    assert_eq!(nearest([0.0, 1.0]), None);
    other
        .put_vectors("m", &[vector("doc:b#0", 0, &[0.0, 1.0])])
        .unwrap();
    assert_eq!(nearest([0.0, 1.0]).as_deref(), Some("doc:b#0"));
    other
        .put_vectors("m", &[vector("doc:b#0", 0, &[0.0, -1.0])])
        .unwrap();
    assert_eq!(nearest([0.0, 1.0]), None);
    other.delete_source("a").unwrap();
    assert_eq!(nearest([1.0, 0.0]), None);
    assert_eq!(nearest([0.0, -1.0]).as_deref(), Some("doc:b#0"));
}
