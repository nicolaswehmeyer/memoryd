//! Several stores searched as one.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use common::{Fixture, day, document, references, store, store_with, turn};
use memoryd::{
    Channel, Entity, Error, Federation, Filter, Hit, Language, Mode, ModelError, Object,
    Observation, Options, Origin, PassageVector, Query, Reference, Reranker, Statistics, Store,
    Turn,
};
use proptest::prelude::*;

fn said(at: u32, author: &str, text: &str) -> Turn {
    turn("user", day(at), text).author(author)
}

/// The same conversations in two stores: what everybody may read, and what was said in private.
fn scopes() -> (Fixture, Fixture) {
    let (public, private) = (store(), store());
    let shared = [
        said(1, "Mira", "The harbour fair starts on Saturday at ten."),
        said(1, "Olin", "Who brings the tent?"),
    ];
    let secret = [
        said(
            1,
            "Mira",
            "I skip the harbour fair, the doctor wants to see me.",
        ),
        said(1, "Olin", "Is it the knee again?"),
    ];
    public.store.put_turns("standup", &shared).unwrap();
    private.store.put_turns("standup", &secret).unwrap();
    for (id, text) in [
        ("tides", "High water is at six."),
        ("boats", "The barge is red."),
    ] {
        public.store.put_document(&document(id, "", text)).unwrap();
    }
    (public, private)
}

fn both<'a>(public: &'a Fixture, private: &'a Fixture) -> Federation<'a> {
    Federation::new()
        .store("public", &public.store)
        .store("private", &private.store)
}

fn of<'h>(hits: &'h [Hit], store: &str) -> Vec<&'h Hit> {
    let is_of = |hit: &&Hit| hit.store.as_deref() == Some(store);
    hits.iter().filter(is_of).collect()
}

#[test]
fn hits_say_which_store_they_are_from() {
    let (public, private) = scopes();
    let stores = both(&public, &private);
    let hits = stores.search("harbour fair").unwrap();
    let found: Vec<_> = hits
        .iter()
        .map(|hit| (hit.store.clone().unwrap(), hit.reference.to_string()))
        .collect();
    // The same reference stands for another turn in each.
    for name in ["public", "private"] {
        assert!(found.contains(&(name.to_owned(), "turn:standup#0".to_owned())));
    }
    // The turn beside a hit is that of its own store.
    let knee = hits.iter().find(|hit| hit.text.contains("knee")).unwrap();
    assert_eq!(knee.store.as_deref(), Some("private"));
    assert_eq!(knee.channels, [Channel::Neighbours]);
    // A store on its own has no name.
    assert!(
        public
            .search("harbour")
            .iter()
            .all(|hit| hit.store.is_none())
    );
}

#[test]
fn limits_count_for_the_whole_result() {
    let (public, private) = scopes();
    let stores = both(&public, &private);
    let hits = stores.search(Query::new("harbour fair").limit(1)).unwrap();
    assert_eq!(hits.len(), 1);
    let budget = 60;
    let hits = stores
        .search(Query::new("harbour fair").budget(budget))
        .unwrap();
    let chars: usize = hits.iter().map(|hit| hit.text.chars().count()).sum();
    assert!(chars <= budget);
    // One conversation in two stores is two sources.
    let hits = stores
        .search(Query::new("harbour fair").per_source(1))
        .unwrap();
    assert_eq!(references(&hits), ["turn:standup#0", "turn:standup#0"]);
    let filter = Filter::default().exclude_sources(["standup"]);
    assert!(
        stores
            .search(Query::new("harbour").filter(filter))
            .unwrap()
            .is_empty()
    );

    let recent = stores
        .search(Query::new("nothing of this").recent(3))
        .unwrap();
    assert_eq!(recent.len(), 3);
    assert!(recent.is_sorted_by_key(|hit| std::cmp::Reverse(hit.time)));
}

#[test]
fn a_context_keeps_the_stores_apart() {
    let (public, private) = scopes();
    let context = both(&public, &private).context("harbour fair").unwrap();
    assert_eq!(
        context.text,
        "## Conversation, Thursday, 2026-01-01 (private)\n\
         Mira: I skip the harbour fair, the doctor wants to see me.\n\
         Olin: Is it the knee again?\n\n\
         ## Conversation, Thursday, 2026-01-01 (public)\n\
         Mira: The harbour fair starts on Saturday at ten.\n\
         Olin: Who brings the tent?"
    );
    assert!(context.confidence.is_some());
}

/// What a store has is ranked the same whatever the others contain.
#[test]
fn separate_numbers_tell_nothing_about_another_store() {
    let (public, private) = scopes();
    for n in 0..40 {
        let text = format!("The barge and the tent, note {n}.");
        public
            .store
            .put_document(&document(&format!("p{n}"), "", &text))
            .unwrap();
    }
    let query = Query::new("water, the red barge or the tent at the fair").limit(50);
    let alone = public.store.search(&query).unwrap();
    let check = |note: &str| {
        let hits = both(&public, &private).search(&query).unwrap();
        let found = of(&hits, "public");
        assert_eq!(found.len(), alone.len(), "{note}");
        for (found, alone) in found.iter().zip(&alone) {
            assert_eq!(found.reference, alone.reference, "{note}");
            assert_eq!(found.scores.evidence, alone.scores.evidence, "{note}");
            assert_eq!(found.scores.confidence, alone.scores.confidence, "{note}");
        }
        found
            .iter()
            .map(|hit| hit.reference.clone())
            .collect::<Vec<_>>()
    };
    let before = check("one conversation");
    for n in 0..200 {
        let text = format!("The barge, the barge, number {n}.");
        private
            .store
            .put_document(&document(&format!("s{n}"), "", &text))
            .unwrap();
    }
    assert_eq!(check("a word that became common"), before);
}

#[test]
fn shared_numbers_are_those_of_one_store() {
    let (first, second, one) = (store(), store(), store());
    let words = [
        "barge", "tent", "harbour", "fair", "water", "knee", "red", "bell",
    ];
    for n in 0..60_usize {
        let text: Vec<&str> = (0..=n % 7)
            .map(|k| words[(n * 5 + k * k) % words.len()])
            .collect();
        let note = document(&format!("d{n}"), "", &text.join(" "));
        let part = if n % 3 == 0 { &second } else { &first };
        part.store.put_document(&note).unwrap();
        one.store.put_document(&note).unwrap();
    }
    let stores = Federation::new()
        .store("first", &first.store)
        .store("second", &second.store)
        .statistics(Statistics::Shared);
    for text in ["barge bell", "red tent water", "knee"] {
        let query = Query::new(text).limit(20).no_budget();
        let expected = one.store.search(&query).unwrap();
        let found = stores.search(&query).unwrap();
        let scores = |hits: &[Hit]| -> Vec<(String, i64)> {
            let score = |hit: &Hit| (hit.scores.fused * 1e9).round() as i64;
            let mut scores: Vec<_> = hits
                .iter()
                .map(|hit| (hit.reference.to_string(), score(hit)))
                .collect();
            scores.sort();
            scores
        };
        assert_eq!(scores(&found), scores(&expected), "{text}");
    }
}

#[test]
fn a_better_store_comes_first_wherever_it_stands() {
    let (poor, good) = (store(), store());
    poor.store
        .put_document(&document(
            "a",
            "",
            "A bell hangs somewhere in this long note about boats.",
        ))
        .unwrap();
    good.store
        .put_document(&document("b", "", "The bell of the red barge."))
        .unwrap();
    for order in [[&poor, &good], [&good, &poor]] {
        let mut stores = Federation::new();
        for (index, fixture) in order.iter().enumerate() {
            stores = stores.store(index.to_string(), &fixture.store);
        }
        let hits = stores.search("bell red barge").unwrap();
        assert_eq!(references(&hits), ["doc:b#0", "doc:a#0"]);
    }
}

#[test]
fn vectors_and_facts_work_across_stores() {
    let (public, private) = scopes();
    let vector = |store: &Store, reference: &str, vector: [f32; 2]| {
        let entry = PassageVector::new(reference.parse().unwrap(), vector.to_vec());
        store.put_vectors("toy", &[entry]).unwrap();
    };
    vector(&public.store, "doc:tides#0", [1.0, 0.0]);
    vector(&public.store, "doc:boats#0", [0.0, 1.0]);
    vector(&private.store, "turn:standup#1", [0.6, 0.8]);
    let entity = Entity::new("person:mira", "Mira");
    private.store.put_entity(&entity).unwrap();
    let fact = Observation::new("person:mira", "sees", Object::value("a doctor"));
    private.store.observe(&[fact.at(day(1))]).unwrap();

    let stores = both(&public, &private);
    let hits = stores
        .search(Query::new("ebb").vector(vec![1.0, 0.1]))
        .unwrap();
    assert_eq!(hits[0].reference.to_string(), "doc:tides#0");
    // The three with a vector, and the turn beside one of them.
    assert_eq!(hits.len(), 4);
    let hits = stores.search("Which doctor sees Mira?").unwrap();
    let card = hits.iter().find(|hit| hit.source.is_none()).unwrap();
    assert_eq!(card.store.as_deref(), Some("private"));

    // A store without vectors still counts by its words.
    private.store.clear_vectors().unwrap();
    let hits = stores
        .search(Query::new("doctor").vector(vec![1.0, 0.1]))
        .unwrap();
    assert!(!of(&hits, "private").is_empty());
    let other = PassageVector::new("turn:standup#0".parse().unwrap(), vec![1.0, 0.0]);
    private.store.put_vectors("another", &[other]).unwrap();
    let error = stores
        .search(Query::new("ebb").vector(vec![1.0, 0.0]))
        .unwrap_err();
    assert!(matches!(error, Error::ModelMismatch { .. }));
}

/// A store that only has facts about what was asked, or a single vector, still has an order.
#[test]
fn a_store_without_the_words_keeps_its_order() {
    let facts = store();
    let turns = [
        "The lease starts in May.",
        "Rent is due.",
        "The landlord called.",
    ];
    let turns = turns.map(|text| said(1, "Olin", text));
    facts.store.put_turns("log", &turns).unwrap();
    let entity = Entity::new("person:mira", "Mira");
    facts.store.put_entity(&entity).unwrap();
    for (n, weight) in [1.0, 5.0, 3.0].into_iter().enumerate() {
        let fact = Observation::new("person:mira", "knows", Object::value(n.to_string()))
            .weight(weight)
            .at(day(1))
            .source(Origin::Item(format!("turn:log#{n}").parse().unwrap()));
        facts.store.observe(&[fact]).unwrap();
    }
    let words = store();
    let query = Query::new("Mira").now(day(9)).limit(50).no_budget();
    let alone = facts.store.search(&query).unwrap();
    for text in [
        None,
        Some("Somebody said Mira once, among many other words."),
    ] {
        if let Some(text) = text {
            words
                .store
                .put_document(&document("weak", "", text))
                .unwrap();
        }
        let hits = both(&words, &facts).search(&query).unwrap();
        assert_eq!(
            promised(&of(&hits, "private")),
            promised(&alone.iter().collect::<Vec<_>>())
        );
        assert!(hits.iter().all(|hit| hit.scores.fused > 0.0));
    }
}

struct Longest;

impl Reranker for Longest {
    fn score(&self, _: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        Ok(passages.iter().map(|text| text.len() as f64).collect())
    }
}

#[test]
fn a_reranker_orders_what_all_stores_have() {
    let (public, private) = scopes();
    let stores = both(&public, &private);
    let hits = stores
        .search_reranked("harbour fair", &Longest, 10)
        .unwrap();
    assert!(hits.is_sorted_by_key(|hit| std::cmp::Reverse(hit.text.len())));
    assert_eq!(hits[0].store.as_deref(), Some("private"));
}

#[test]
fn what_cannot_be_searched_together_is_an_error() {
    let (public, private) = scopes();
    let field = |stores: Federation<'_>| match stores.search("fair").unwrap_err() {
        Error::InvalidInput { field, .. } => field.into_owned(),
        error => panic!("{error}"),
    };
    let same = Federation::new()
        .store("a", &public.store)
        .store("b", &public.store);
    assert_eq!(field(same), "federation.store");
    let named = Federation::new()
        .store("a", &public.store)
        .store("a", &private.store);
    assert_eq!(field(named), "federation.store");
    // Languages are no obstacle.
    let german = store_with(Options::default().languages([Language::German]));
    let mixed = Federation::new()
        .store("en", &public.store)
        .store("de", &german.store);
    for statistics in [Statistics::Separate, Statistics::Shared] {
        let hits = mixed.clone().statistics(statistics).search("fair").unwrap();
        assert!(!hits.is_empty());
    }
    for statistics in [Statistics::Separate, Statistics::Shared] {
        let nothing = Federation::new().statistics(statistics);
        assert!(nothing.search("fair").unwrap().is_empty());
    }

    let stores = both(&public, &private);
    private.store.close().unwrap();
    assert!(matches!(stores.search("fair"), Err(Error::Closed)));
}

/// Writers, readers and a close go on side by side. A search sees whole writes or none, and ends with a result or with the
/// news that a store is closed.
#[test]
fn stores_can_be_written_and_closed_meanwhile() {
    let (public, private) = scopes();
    let ((public, _first), (private, _second)) = (public.into_parts(), private.into_parts());
    let (public, private) = (Arc::new(public), Arc::new(private));
    let is_done = AtomicBool::new(false);
    thread::scope(|scope| {
        for store in [&public, &private] {
            scope.spawn(|| {
                for n in 0..60 {
                    let pair = [said(2, "Ines", "ferry one"), said(2, "Ines", "ferry two")];
                    store.put_turns(format!("pair-{n}"), &pair).unwrap();
                }
            });
        }
        let searches: Vec<_> = (0..3)
            .map(|_| {
                scope.spawn(|| {
                    let mut closed = 0;
                    while !is_done.load(Ordering::Relaxed) {
                        let stores = Federation::new()
                            .store("public", &public)
                            .store("private", &private);
                        let query = Query::new("ferry").limit(1000).no_budget();
                        match stores.search(query) {
                            Ok(hits) => assert!(hits.len().is_multiple_of(2)),
                            Err(Error::Closed) => closed += 1,
                            Err(error) => panic!("{error}"),
                        }
                    }
                    closed
                })
            })
            .collect();
        thread::sleep(std::time::Duration::from_millis(200));
        while private.stats().unwrap().turns < 122 {
            thread::yield_now();
        }
        private.close().unwrap();
        thread::sleep(std::time::Duration::from_millis(50));
        is_done.store(true, Ordering::Relaxed);
        let closed: usize = searches
            .into_iter()
            .map(|search| search.join().unwrap())
            .sum();
        assert!(closed > 0);
    });
}

/// What a passage has besides its words: a vector, and a fact about somebody that names it as its source.
type Extra = (Option<(i8, i8)>, bool);

const WORDS: [&str; 9] = [
    "heron", "barge", "tent", "bell", "water", "knee", "ferry", "plank", "rope",
];

fn written(words: &[usize]) -> String {
    let words: Vec<_> = words.iter().map(|word| WORDS[*word]).collect();
    words.join(" ")
}

fn direction((x, y): (i8, i8)) -> Vec<f32> {
    // Never zero, which has no direction.
    vec![f32::from(x) + 0.5, f32::from(y) + 0.5]
}

fn filled(notes: &[(Vec<usize>, Extra)]) -> Fixture {
    let fixture = store();
    let entity = Entity::new("person:mira", "Mira");
    fixture.store.put_entity(&entity).unwrap();
    for (n, (words, (vector, has_fact))) in notes.iter().enumerate() {
        let id = format!("d{n}");
        let note = document(&id, "", &written(words));
        fixture.store.put_document(&note).unwrap();
        let item: Reference = format!("doc:{id}#0").parse().unwrap();
        if let Some(vector) = vector {
            let vector = PassageVector::new(item.clone(), direction(*vector));
            fixture.store.put_vectors("toy", &[vector]).unwrap();
        }
        if *has_fact {
            let fact = Observation::new("person:mira", "saw", Object::value(id))
                .weight(n as f64 + 1.0)
                .at(day(1))
                .source(Origin::Item(item));
            fixture.store.observe(&[fact]).unwrap();
        }
    }
    fixture
}

fn notes() -> impl Strategy<Value = Vec<(Vec<usize>, Extra)>> {
    let vector = prop::option::of((-4..4_i8, -4..4_i8));
    let words = prop::collection::vec(0..9_usize, 1..12);
    prop::collection::vec((words, (vector, any::<bool>())), 0..14)
}

/// What the documentation promises to be independent of the other stores.
fn promised(hits: &[&Hit]) -> Vec<(String, [Option<f64>; 3])> {
    let scores = |hit: &Hit| {
        [
            hit.scores.evidence,
            hit.scores.confidence,
            hit.scores.similarity,
        ]
    };
    hits.iter()
        .map(|hit| (hit.reference.to_string(), scores(hit)))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// The hits of a store have the order, the evidence, the confidence and the similarity they have alone, whatever is in
    /// the other store and whichever channel finds them. With a limit there are fewer of them, from the end.
    #[test]
    fn every_store_keeps_its_own_order(
        first in notes(),
        second in notes(),
        asked in prop::collection::vec(0..9_usize, 0..5),
        names_mira in any::<bool>(),
        vector in prop::option::of((-4..4_i8, -4..4_i8)),
        by_words in any::<bool>(),
        inject in any::<bool>(),
        limit in 1..12_usize,
    ) {
        let parts = [filled(&first), filled(&second)];
        let mode = if inject { Mode::Inject } else { Mode::Ask };
        let name = if names_mira { "Mira " } else { "" };
        let mut query = Query::new(format!("{name}{}", written(&asked)))
            .mode(mode)
            .now(day(9))
            .limit(100)
            .no_budget();
        query.vector = vector.map(direction);
        query.channels.lexical = by_words;
        let hits = both(&parts[0], &parts[1]).search(&query).unwrap();
        let some = both(&parts[0], &parts[1]).search(query.clone().limit(limit)).unwrap();
        prop_assert!(some.len() <= limit);
        for (name, part) in [("public", &parts[0]), ("private", &parts[1])] {
            let alone = part.store.search(&query).unwrap();
            let alone = promised(&alone.iter().collect::<Vec<_>>());
            let one = Federation::new().store(name, &part.store).search(&query).unwrap();
            prop_assert_eq!(&promised(&one.iter().collect::<Vec<_>>()), &alone);
            prop_assert_eq!(&promised(&of(&hits, name)), &alone);
            let some = promised(&of(&some, name));
            prop_assert!(alone.starts_with(&some), "{:?} {:?}", some, alone);
        }
    }
}
