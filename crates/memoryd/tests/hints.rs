//! Text that is searched and never returned.

mod common;

use common::{Fixture, day, document, paragraph, references, store, store_with, turn};
use memoryd::{
    Embedder, Error, Filter, Hint, ItemKind, Mode, ModelError, Options, Origin, Query, Reference,
};

fn on(reference: &str, text: &str) -> Hint {
    Hint::new(item(reference), text)
}

fn item(reference: &str) -> Origin {
    Origin::Item(reference.parse().unwrap())
}

fn source(id: &str) -> Origin {
    Origin::Source(id.to_owned())
}

/// A document of two passages and a conversation.
fn filled() -> Fixture {
    let fixture = store();
    let text = format!(
        "# Kiln\n\n{}# Glaze\n\n{}",
        paragraph("firing", 700),
        paragraph("ash", 700)
    );
    let stored = fixture
        .store
        .put_document(&document("pottery", "Pottery", &text))
        .unwrap();
    assert_eq!(stored.references.len(), 2);
    let turns = [
        turn("user", day(2), "It leaves at 7:40 from platform 3."),
        turn("assistant", day(3), "Noted."),
    ];
    fixture.store.put_turns("trip", &turns).unwrap();
    fixture
}

#[test]
fn hints_find_an_item_and_are_in_nothing_that_is_returned() {
    let fixture = filled();
    let store = &fixture.store;
    assert!(fixture.search("railway departure").is_empty());
    let hints = [
        on("turn:trip#0", "railway departure"),
        on("doc:pottery#1", "stoneware recipe"),
    ];
    assert_eq!(store.put_hints(&hints).unwrap(), 2);
    assert_eq!(store.put_hints(&hints).unwrap(), 0);

    for mode in [Mode::Ask, Mode::Inject] {
        let query = Query::new("railway departure").mode(mode);
        let context = store.context(&query).unwrap();
        assert_eq!(context.hits[0].reference.to_string(), "turn:trip#0");
        assert!(!serde_json::to_string(&context).unwrap().contains("railway"));
    }
    assert_eq!(fixture.references("stoneware")[0], "doc:pottery#1");
    let opened = store.open_item(&"turn:trip#0".parse().unwrap()).unwrap();
    assert!(!format!("{opened:?}").contains("railway"));
    assert!(
        !store
            .document("pottery")
            .unwrap()
            .text
            .contains("stoneware")
    );
    assert!(!format!("{:?}", store.turns("trip").unwrap()).contains("railway"));
    let pending = store.pending_vectors(9).unwrap();
    assert!(pending.iter().all(|passage| passage.hints.is_none()));
    assert_eq!(
        store.hint(&item("turn:trip#0")).unwrap().unwrap(),
        "railway departure"
    );
}

#[test]
fn hints_of_a_source_count_for_all_its_passages() {
    let fixture = filled();
    let store = &fixture.store;
    store
        .put_hints(&[Hint::new(source("trip"), "excursion")])
        .unwrap();
    let mut found = fixture.references("excursion");
    found.sort();
    assert_eq!(found, ["turn:trip#0", "turn:trip#1"]);
    // Also for what comes later.
    let later = turn("user", day(4), "Bring boots.");
    store.put_turns("trip", &[later]).unwrap();
    assert_eq!(fixture.references("excursion").len(), 3);
    store
        .put_hints(&[Hint::new(source("trip"), "hike")])
        .unwrap();
    assert!(fixture.search("excursion").is_empty());
    assert_eq!(fixture.references("hike").len(), 3);
}

#[test]
fn hints_go_with_the_text_they_are_about() {
    let fixture = filled();
    let store = &fixture.store;
    let all = [
        on("turn:trip#0", "railway"),
        on("doc:pottery#0", "oven"),
        on("doc:pottery#1", "stoneware"),
        Hint::new(source("pottery"), "ceramics"),
        Hint::new(source("trip"), "excursion"),
    ];
    store.put_hints(&all).unwrap();
    let text = format!(
        "# Kiln\n\n{}# Glaze\n\n{}",
        paragraph("firing", 700),
        paragraph("salt", 700)
    );
    let stored = store
        .put_document(&document("pottery", "Pottery", &text))
        .unwrap();
    assert_eq!((stored.unchanged, stored.removed), (1, 1));
    assert_eq!(fixture.references("oven"), ["doc:pottery#0"]);
    assert!(fixture.search("stoneware").is_empty());
    assert_eq!(fixture.references("ceramics").len(), 1);
    assert_eq!(store.stats().unwrap().hints, 4);

    assert_eq!(
        store.delete_hints(&[item("doc:pottery#0")]).unwrap().hints,
        1
    );
    assert_eq!(
        store.delete_hints(&[item("doc:pottery#0")]).unwrap().hints,
        0
    );
    assert!(fixture.search("oven").is_empty());

    let turn = "turn:trip#0".parse().unwrap();
    assert_eq!(store.delete_turn(&turn).unwrap().hints, 1);
    assert!(fixture.search("railway").is_empty());
    assert_eq!(store.delete_source("trip").unwrap().hints, 1);
    assert_eq!(store.delete_source("pottery").unwrap().hints, 1);
    assert_eq!(fixture.count("SELECT count(*) FROM hints"), 0);
    assert_eq!(fixture.rows(), (0, 0, 0));
}

#[test]
fn what_is_pending_is_what_nobody_has_looked_at() {
    let fixture = filled();
    let store = &fixture.store;
    let long = turn("user", day(5), &paragraph("tides", 3000));
    store.put_turns("trip", &[long]).unwrap();
    let turns = Filter::default().kinds([ItemKind::Turn]);
    let pending = store.pending_hints(&turns, 10).unwrap();
    // A long turn is one item, with all of its text.
    assert_eq!(pending.len(), 3);
    assert!(pending[2].text.chars().count() >= 3000);
    assert_eq!(store.pending_hints(&Filter::default(), 1).unwrap().len(), 1);

    let hints: Vec<_> = pending
        .iter()
        .map(|item| Hint::new(Origin::Item(item.reference.clone()), ""))
        .collect();
    // Nothing to say is an answer too.
    store.put_hints(&hints).unwrap();
    assert!(store.pending_hints(&turns, 10).unwrap().is_empty());
    assert_eq!(
        store.pending_hints(&Filter::default(), 10).unwrap().len(),
        2
    );
}

#[test]
fn hints_are_redacted_and_checked() {
    let fixture = filled();
    let store = &fixture.store;
    let key = format!("sk-{}", "a1b2c3d4e5f6g7h8i9j0k1l2");
    store.put_hints(&[on("turn:trip#1", &key)]).unwrap();
    assert!(
        !store
            .hint(&item("turn:trip#1"))
            .unwrap()
            .unwrap()
            .contains(&key)
    );

    let entity = Origin::Item(Reference::Entity { id: "mira".into() });
    let wrong = [on("turn:trip#0", "platform"), Hint::new(entity, "a person")];
    let error = store.put_hints(&wrong).unwrap_err();
    assert!(matches!(error, Error::InvalidInput { field, .. } if field == "hint.target"));
    // All or none.
    assert_eq!(store.hint(&item("turn:trip#0")).unwrap(), None);
    for missing in [item("turn:trip#9"), source("nowhere")] {
        let error = store.put_hints(&[Hint::new(missing, "x")]).unwrap_err();
        assert!(matches!(error, Error::NotFound(_)));
    }
}

/// Many hints do not make a short text a long one, and its own words count as before.
#[test]
fn hints_leave_the_length_of_a_text_alone() {
    let score = |hints: &str| {
        let fixture = store();
        for (id, text) in [("a", "The ferry is late."), ("b", "The barge is early.")] {
            fixture.store.put_document(&document(id, "", text)).unwrap();
        }
        fixture.store.put_hints(&[on("doc:a#0", hints)]).unwrap();
        fixture.search("ferry late")[0].scores
    };
    assert_eq!(
        score(""),
        score("one two three four five six seven eight nine")
    );
}

/// Counts the words it knows.
struct Words;

impl Embedder for Words {
    fn model(&self) -> &str {
        "words"
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        texts.iter().map(|text| self.embed_query(text)).collect()
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        let count = |word| 0.1 + text.matches(word).count() as f32;
        Ok(vec![count("railway"), count("platform"), count("late")])
    }
}

#[test]
fn hints_are_embedded_on_request() {
    let fixture = store_with(Options::default().embed_hints(true));
    let store = &fixture.store;
    let turns = [
        turn("user", day(2), "It leaves from platform 3."),
        turn("user", day(3), "It is late."),
    ];
    store.put_turns("trip", &turns).unwrap();
    assert_eq!(store.embed_pending(&Words).unwrap(), 2);
    let similarity = || {
        let vector = Words.embed_query("railway").unwrap();
        let hits = store.search(Query::new("railway").vector(vector)).unwrap();
        let place = references(&hits).iter().position(|r| r == "turn:trip#1");
        hits[place.unwrap()].scores.similarity.unwrap()
    };
    let before = similarity();
    store.put_hints(&[on("turn:trip#1", "railway")]).unwrap();
    let pending = store.pending_vectors(9).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].text_to_embed(), "It is late.\nrailway");
    // Until then the old vector serves.
    assert_eq!(similarity(), before);
    assert_eq!(store.embed_pending(&Words).unwrap(), 1);
    assert!(similarity() > before);
    assert_eq!(store.stats().unwrap().vectors, 2);

    store.delete_hints(&[item("turn:trip#1")]).unwrap();
    assert_eq!(store.embed_pending(&Words).unwrap(), 1);
    assert_eq!(similarity(), before);
}
