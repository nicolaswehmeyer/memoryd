//! One question in several phrasings.

mod common;

use common::{document, store};
use memoryd::{Error, Federation, Mode, ModelError, Phrasing, Query, Reranker};

fn notes() -> common::Fixture {
    let fixture = store();
    for (id, text) in [
        ("dinghy", "The dinghy lies behind the clubhouse."),
        ("boat", "The boat needs a new sail before the race."),
        ("bread", "Rye bread needs a sourdough and three hours."),
        ("oven", "The oven at the clubhouse is broken."),
    ] {
        fixture.store.put_document(&document(id, "", text)).unwrap();
    }
    fixture
}

#[test]
fn every_phrasing_finds_its_own_and_an_item_comes_once() {
    let fixture = notes();
    let query = Query::new("Where is the small boat?")
        .phrasings(["Where is the dinghy?", "dinghy clubhouse"]);
    let hits = fixture.store.search(query).unwrap();
    let mut references = common::references(&hits);
    let dinghy = &hits[references
        .iter()
        .position(|reference| reference == "doc:dinghy#0")
        .unwrap()];
    // Both words, as the last one asks for.
    assert_eq!(dinghy.scores.evidence, Some(1.0));
    assert!(dinghy.phrasing > Some(0));
    let boat = hits
        .iter()
        .find(|hit| hit.reference.to_string() == "doc:boat#0");
    assert_eq!(boat.unwrap().phrasing, Some(0));
    references.sort_unstable();
    references.dedup();
    assert_eq!(references.len(), hits.len());
    // Without others there is nothing to say.
    assert!(
        fixture
            .search("dinghy")
            .iter()
            .all(|hit| hit.phrasing.is_none())
    );
}

/// Neither lowers what another one finds, nor do several weak matches make a good one.
#[test]
fn another_phrasing_adds_and_never_adds_up() {
    let fixture = notes();
    let alone = fixture.search("dinghy clubhouse");
    let with = Query::new("dinghy clubhouse").phrasings(["sourdough", "nothing of this", ""]);
    let with = fixture.store.search(with).unwrap();
    for hit in &alone {
        let same = with.iter().find(|other| other.reference == hit.reference);
        let same = same.unwrap();
        assert!(same.scores.evidence >= hit.scores.evidence);
        assert!(same.scores.confidence >= hit.scores.confidence);
    }
    assert!(with.len() > alone.len());

    let weak = [
        "Who sold the oven to the painter?",
        "Which painter owns the clubhouse?",
        "Is the painter broken?",
    ];
    for text in weak {
        let query = Query::new(text).mode(Mode::Inject);
        assert!(fixture.store.search(query).unwrap().is_empty(), "{text}");
    }
    let together = Query::new(weak[0])
        .phrasings(weak[1..].iter().copied())
        .mode(Mode::Inject);
    assert!(fixture.store.search(together).unwrap().is_empty());
}

#[test]
fn the_limits_count_for_the_merged_result() {
    let fixture = notes();
    let query = Query::new("dinghy").phrasings(["sourdough", "sail", "oven"]);
    assert_eq!(fixture.store.search(query.clone()).unwrap().len(), 4);
    let two = fixture.store.search(query.clone().limit(2)).unwrap();
    assert_eq!(two.len(), 2);
    let budget = fixture.store.search(query.budget(80)).unwrap();
    let chars: usize = budget.iter().map(|hit| hit.text.chars().count()).sum();
    assert!(chars <= 80, "{chars}");
}

#[test]
fn too_many_phrasings_are_an_error() {
    let fixture = notes();
    let field = |query: Query| match fixture.store.search(query).unwrap_err() {
        Error::InvalidInput { field, .. } => field.into_owned(),
        error => panic!("{error}"),
    };
    let many = vec!["boat"; Query::MAX_PHRASINGS + 1];
    assert_eq!(field(Query::new("boat").phrasings(many)), "query.phrasings");
    let typed = Query::new("boat").phrasings(["sail"]).mode(Mode::Typeahead);
    assert_eq!(field(typed), "query.phrasings");
    let vector = Query::new("boat").phrasings([Phrasing::new("sail").vector(vec![f32::NAN])]);
    assert_eq!(field(vector), "query.vector");
}

#[test]
fn a_phrasing_is_a_text_or_an_object_in_json() {
    let query: Query = serde_json::from_str(
        r#"{"text": "a", "phrasings": ["b", {"text": "c", "vector": [1.0]}]}"#,
    )
    .unwrap();
    let expected = [Phrasing::new("b"), Phrasing::new("c").vector(vec![1.0])];
    assert_eq!(query, Query::new("a").phrasings(expected));
}

struct Same;

impl Reranker for Same {
    fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        let is_in = |text: &String| f64::from(u8::from(text.contains(query)));
        Ok(passages.iter().map(is_in).collect())
    }
}

/// A model reads a passage together with the phrasing that found it, also from several stores.
#[test]
fn several_stores_and_a_reranker_take_phrasings() {
    let (fixture, other) = (notes(), store());
    let note = document("sail", "", "Where the spare sail is.");
    other.store.put_document(&note).unwrap();
    let query = Query::new("bread sail").phrasings(["sourdough"]);
    let hits = fixture.store.search_reranked(&query, &Same, 10).unwrap();
    assert_eq!(hits[0].reference.to_string(), "doc:bread#0");

    let stores = Federation::new()
        .store("a", &fixture.store)
        .store("b", &other.store);
    let hits = stores
        .search(Query::new("sourdough").phrasings(["spare sail"]))
        .unwrap();
    let stores: Vec<_> = hits.iter().map(|hit| hit.store.as_deref()).collect();
    assert!(stores.contains(&Some("a")) && stores.contains(&Some("b")));
}
