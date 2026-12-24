mod common;

use common::{document, paragraph, store, turn};
use memoryd::{Channels, Document, Embedder, Error, Missing, ModelError, PassageVector, Query};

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
    assert!(matches!(
        put("m", &[vector("doc:a#0", 0, &[f32::NAN, 1.0])]),
        Err(Error::InvalidInput { field, .. }) if field == "vector.vector"
    ));
    assert!(matches!(
        put("m", &[vector("doc:a#7", 0, &[1.0, 1.0])]),
        Err(Error::NotFound(Missing::Item(_)))
    ));
    assert!(matches!(
        put("m", &[vector("doc:a#0", 3, &[1.0, 1.0])]),
        Err(Error::NotFound(Missing::Part { part: 3, .. }))
    ));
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

#[test]
fn a_store_that_lost_its_last_vector_takes_another_model() {
    let fixture = store();
    for id in ["a", "b"] {
        fixture.store.put_document(&document(id, "", id)).unwrap();
    }
    let put = |model: &str, reference: &str, numbers: &[f32]| {
        fixture
            .store
            .put_vectors(model, &[vector(reference, 0, numbers)])
    };
    put("m", "doc:a#0", &[1.0, 0.0]).unwrap();
    let near = |numbers: Vec<f32>| {
        let query = Query::new("").vector(numbers).min_similarity(0.9);
        common::references(&fixture.store.search(&query).unwrap())
    };
    assert_eq!(near(vec![1.0, 0.0]), ["doc:a#0"]);
    fixture.store.delete_source("a").unwrap();
    let stats = fixture.store.stats().unwrap();
    assert_eq!((stats.vector_model, stats.vector_dimension), (None, None));
    put("n", "doc:b#0", &[0.0, 1.0, 0.0]).unwrap();
    assert_eq!(near(vec![0.0, 1.0, 0.0]), ["doc:b#0"]);

    // The only vector can be replaced without the model being forgotten.
    put("n", "doc:b#0", &[1.0, 0.0, 0.0]).unwrap();
    assert!(near(vec![0.0, 1.0, 0.0]).is_empty());
    assert_eq!(near(vec![1.0, 0.0, 0.0]), ["doc:b#0"]);
}

#[test]
fn a_vector_of_zeros_marks_a_passage_as_done() {
    let fixture = store();
    for id in ["a", "b"] {
        fixture.store.put_document(&document(id, "", id)).unwrap();
    }
    let put = |entries: &[PassageVector]| fixture.store.put_vectors("m", entries).unwrap();
    put(&[
        vector("doc:a#0", 0, &[0.0, 0.0]),
        vector("doc:b#0", 0, &[1.0, 0.0]),
    ]);
    assert!(fixture.store.pending_vectors(10).unwrap().is_empty());
    let all = Query::new("").vector(vec![1.0, 0.0]).min_similarity(-1.0);
    let found = || common::references(&fixture.store.search(&all).unwrap());
    assert_eq!(found(), ["doc:b#0"]);
    // In both directions, while the vectors are in memory.
    put(&[
        vector("doc:a#0", 0, &[1.0, 0.0]),
        vector("doc:b#0", 0, &[0.0, 0.0]),
    ]);
    assert_eq!(found(), ["doc:a#0"]);
    put(&[vector("doc:b#0", 0, &[0.0, 1.0])]);
    assert_eq!(found(), ["doc:a#0", "doc:b#0"]);
}

#[test]
fn passages_without_a_vector_are_listed_until_they_have_one() {
    let fixture = store();
    for id in ["a", "b", "c"] {
        fixture.store.put_document(&document(id, "", id)).unwrap();
    }
    let pending = || -> Vec<String> {
        let pending = fixture.store.pending_vectors(10).unwrap();
        pending.iter().map(|p| p.reference.to_string()).collect()
    };
    fixture
        .store
        .put_vectors("m", &[vector("doc:b#0", 0, &[1.0])])
        .unwrap();
    assert_eq!(pending(), ["doc:a#0", "doc:c#0"]);
    fixture.store.delete_source("a").unwrap();
    fixture
        .store
        .put_document(&document("b", "", "new"))
        .unwrap();
    assert_eq!(pending(), ["doc:c#0", "doc:b#1"]);
    fixture
        .store
        .put_vectors("m", &[vector("doc:c#0", 0, &[1.0])])
        .unwrap();
    fixture.store.clear_vectors().unwrap();
    assert_eq!(pending(), ["doc:c#0", "doc:b#1"]);
}

#[test]
fn a_query_vector_is_checked_with_or_without_stored_vectors() {
    let fixture = store();
    fixture.store.put_document(&document("a", "", "a")).unwrap();
    for _ in 0..2 {
        for bad in [vec![], vec![0.0, 0.0], vec![f32::NAN, 1.0]] {
            let error = fixture
                .store
                .search(Query::new("a").vector(bad))
                .unwrap_err();
            assert!(matches!(error, Error::InvalidInput { field, .. } if field == "query.vector"));
        }
        fixture
            .store
            .put_vectors("m", &[vector("doc:a#0", 0, &[1.0, 1.0])])
            .unwrap();
    }
}

#[test]
fn what_is_embedded_names_who_spoke_and_what_it_is_about() {
    let fixture = store();
    let turns = [
        turn("user", common::day(1), "I moved to Quillhaven.").author("Mira"),
        turn("assistant", common::day(1), "How is it there?"),
    ];
    fixture.store.put_turns("chat", &turns).unwrap();
    let text = "# Kiln\n\n## Firing\n\nTwelve hours at 1040 degrees.\n";
    let document = Document::new("kiln", text).title("Pottery");
    fixture.store.put_document(&document).unwrap();
    let pending = fixture.store.pending_vectors(10).unwrap();
    assert_eq!(pending[0].author.as_deref(), Some("Mira"));
    assert_eq!(pending[1].role.as_deref(), Some("assistant"));
    let texts: Vec<_> = pending.iter().map(|p| p.text_to_embed()).collect();
    assert_eq!(texts[0], "Mira: I moved to Quillhaven.");
    assert_eq!(texts[1], "How is it there?");
    // The headings are in the passage already, and nothing is said twice.
    assert_eq!(
        texts[2],
        "Pottery\n# Kiln\n\n## Firing\n\nTwelve hours at 1040 degrees."
    );
    let long = format!(
        "# Kiln\n\n## Glaze\n\n{}{}",
        common::paragraph("glaze", 1000),
        common::paragraph("colour", 1000)
    );
    let document = Document::new("glaze", long).title("Kiln");
    fixture.store.put_document(&document).unwrap();
    let pending = fixture.store.pending_vectors(10).unwrap();
    let texts: Vec<_> = pending[3..].iter().map(|p| p.text_to_embed()).collect();
    assert!(
        texts[0].starts_with("# Kiln\n\n## Glaze\n\nSentence"),
        "{}",
        texts[0]
    );
    // Further down only the path says where a passage is.
    assert!(
        texts[1].starts_with("Kiln > Glaze\nSentence"),
        "{}",
        texts[1]
    );
}

#[test]
fn the_threshold_belongs_to_the_model() {
    let fixture = store();
    fixture.store.put_document(&document("a", "", "a")).unwrap();
    assert!(fixture.store.set_min_similarity(Some(0.5)).is_err());
    let put = |model: &str| {
        fixture
            .store
            .put_vectors(model, &[vector("doc:a#0", 0, &[1.0, 0.0])])
            .unwrap();
    };
    let recorded = || fixture.store.stats().unwrap().vector_min_similarity;
    put("m");
    assert_eq!(recorded(), None);
    fixture.store.set_min_similarity(Some(0.5)).unwrap();
    assert_eq!(recorded(), Some(0.5));
    assert!(fixture.store.set_min_similarity(Some(f64::NAN)).is_err());

    let mut exported = Vec::new();
    fixture.store.export(&mut exported).unwrap();
    let copy = fixture.path().with_file_name("copy.db");
    let copy = memoryd::Store::import(copy, exported.as_slice(), memoryd::Options::default());
    let stats = copy.unwrap().stats().unwrap();
    assert_eq!(stats.vector_min_similarity, Some(0.5));

    fixture.store.clear_vectors().unwrap();
    put("n");
    assert_eq!(recorded(), None);
}

/// Looks for a word; the vector says whether it is there.
struct Spotter;

impl Embedder for Spotter {
    fn model(&self) -> &str {
        "spotter"
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        texts.iter().map(|text| self.embed_query(text)).collect()
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        let found = |word| f32::from(u8::from(text.contains(word)));
        Ok(vec![found("Mira"), found("heron"), 0.5])
    }
}

#[test]
fn an_embedder_gives_every_passage_a_vector() {
    let fixture = store();
    let turns: Vec<_> = (0..300)
        .map(|n| turn("user", common::day(1), &format!("Line {n}.")).author("Bram"))
        .collect();
    fixture.store.put_turns("log", &turns).unwrap();
    let turns = [turn("user", common::day(2), "I moved.").author("Mira")];
    fixture.store.put_turns("chat", &turns).unwrap();
    assert_eq!(fixture.store.embed_pending(&Spotter).unwrap(), 301);
    assert_eq!(fixture.store.embed_pending(&Spotter).unwrap(), 0);
    let vector = Spotter.embed_query("Mira").unwrap();
    let hits = fixture.store.search(Query::new("").vector(vector)).unwrap();
    assert_eq!(hits[0].reference.to_string(), "turn:chat#0");
}

#[test]
fn an_embedder_can_fail() {
    struct Broken(bool);
    impl Embedder for Broken {
        fn model(&self) -> &str {
            "broken"
        }
        fn embed_passages(&self, _: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
            if self.0 {
                Ok(Vec::new())
            } else {
                Err("no such file".into())
            }
        }
        fn embed_query(&self, _: &str) -> Result<Vec<f32>, ModelError> {
            Err("no such file".into())
        }
    }
    let fixture = store();
    assert_eq!(fixture.store.embed_pending(&Broken(false)).unwrap(), 0);
    fixture.store.put_document(&document("a", "", "a")).unwrap();
    for broken in [Broken(false), Broken(true)] {
        let failed = fixture.store.embed_pending(&broken);
        assert!(matches!(failed, Err(Error::Model(_))));
    }
    assert_eq!(fixture.store.stats().unwrap().vectors, 0);
}
