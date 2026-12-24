mod common;

use common::{Fixture, day, document, paragraph, references, store, turn};
use memoryd::{
    Channel, Channels, Document, Entity, Error, Filter, Fusion, ItemKind, Language, Mode, Object,
    Observation, Options, Origin, PassageVector, Query,
};

fn small_store() -> Fixture {
    let fixture = store();
    for (id, title, text) in [
        (
            "retries",
            "Retry policy",
            "Payments are retried three times with a growing delay.",
        ),
        (
            "export",
            "Invoice export",
            "The invoice export runs nightly and writes one file per customer.",
        ),
        (
            "garden",
            "Garden",
            "The tomatoes need a trellis before June.",
        ),
        (
            "config",
            "Configuration",
            "parse_config() in src/config/load.rs fails with E0502 since v1.4.2.",
        ),
    ] {
        fixture
            .store
            .put_document(&document(id, title, text))
            .unwrap();
    }
    fixture
        .store
        .put_turns(
            "chat",
            &[
                turn("user", day(2), "Why does the nightly job take so long?"),
                turn(
                    "assistant",
                    day(2),
                    "It writes every invoice twice. I suggest batching.",
                ),
            ],
        )
        .unwrap();
    fixture
}

fn only(channels: Channels, text: &str) -> Query {
    Query {
        channels,
        ..Query::new(text)
    }
}

#[test]
fn words_are_found_in_every_form() {
    let fixture = small_store();
    assert_eq!(
        fixture.references("how often do we retry a payment")[0],
        "doc:retries#0"
    );
    assert_eq!(fixture.references("exporting invoices")[0], "doc:export#0");
    let hit = &fixture.search("trellis for tomato plants")[0];
    assert_eq!(hit.title.as_deref(), Some("Garden"));
    assert_eq!(hit.kind, ItemKind::Document);
    assert_eq!(hit.time, Some(day(1)));
    assert_eq!(hit.channels, [Channel::Lexical]);
    assert!(hit.scores.evidence.unwrap() > 1.0);
}

#[test]
fn identifiers_match_as_typed() {
    let fixture = small_store();
    for query in [
        "parse_config",
        "E0502",
        "e0502",
        "v1.4.2",
        "src/config/load.rs",
        "load.rs",
    ] {
        assert_eq!(fixture.references(query), ["doc:config#0"], "{query}");
    }
    assert!(fixture.search("E0503").is_empty());
    assert!(fixture.search("v1.4.3").is_empty());
}

#[test]
fn turns_carry_role_author_and_time() {
    let fixture = small_store();
    let hit = &fixture.search("batching")[0];
    assert_eq!(hit.reference.to_string(), "turn:chat#1");
    assert_eq!(hit.role.as_deref(), Some("assistant"));
    assert_eq!((hit.kind, hit.time), (ItemKind::Turn, Some(day(2))));
}

#[test]
fn an_unrelated_query_finds_nothing() {
    let fixture = small_store();
    for mode in [Mode::Ask, Mode::Inject] {
        for text in ["", "   ", "?!", "opera tickets in Vienna"] {
            let hits = fixture.store.search(&Query::new(text).mode(mode)).unwrap();
            assert!(hits.is_empty(), "{text:?} found {hits:?}");
        }
    }
}

#[test]
fn the_strict_gate_wants_more_than_one_word() {
    let fixture = small_store();
    let inject = |text: &str| {
        references(
            &fixture
                .store
                .search(&Query::new(text).mode(Mode::Inject))
                .unwrap(),
        )
    };
    assert_eq!(
        fixture.references("Is a delay likely on the train line?"),
        ["doc:retries#0"]
    );
    assert!(inject("Is a delay likely on the train line?").is_empty());
    assert_eq!(inject("retry payments after a delay"), ["doc:retries#0"]);
    let open = Query {
        min_evidence: Some(0.0),
        ..Query::new("delay on the train").mode(Mode::Inject)
    };
    assert_eq!(fixture.store.search(&open).unwrap().len(), 1);
}

#[test]
fn evidence_does_not_depend_on_the_size_of_the_store() {
    let fixture = small_store();
    let evidence = |fixture: &Fixture| fixture.search("trellis")[0].scores.evidence.unwrap();
    let small = evidence(&fixture);
    for n in 0..400 {
        // As long as the others, because the average length is part of BM25.
        let text = format!("Filler number {n} is about nothing in particular today.");
        fixture
            .store
            .put_document(&document(&format!("f{n}"), "Filler", &text))
            .unwrap();
    }
    let large = evidence(&fixture);
    assert!((small - large).abs() < 0.25, "{small} and {large}");
}

#[test]
fn common_words_do_not_count_while_a_rarer_one_remains() {
    let fixture = store();
    for n in 0..200 {
        let word = if n == 7 { "zephyr" } else { "breeze" };
        let text = format!("Report {n}: a gentle {word} over the harbour.");
        fixture
            .store
            .put_document(&document(&format!("r{n}"), "", &text))
            .unwrap();
    }
    assert_eq!(fixture.references("harbour zephyr"), ["doc:r7#0"]);
    // Alone, a word that is everywhere says nothing.
    assert!(fixture.search("harbour").is_empty());
}

#[test]
fn hits_of_one_source_are_limited_and_neighbours_merged() {
    let fixture = store();
    let text: String = ["one", "two", "three", "four", "five"]
        .iter()
        .map(|name| format!("# Section {name}\n\n{}", paragraph("glaciers", 600)))
        .collect();
    let stored = fixture
        .store
        .put_document(&document("ice", "Ice", &text))
        .unwrap();
    assert_eq!(stored.references.len(), 5);
    fixture
        .store
        .put_document(&document("other", "Other", "A note on glaciers."))
        .unwrap();

    let search = |per_source| {
        let query = Query {
            per_source,
            budget: 100_000,
            ..Query::new("glaciers")
        };
        fixture.store.search(&query).unwrap()
    };
    let hits = search(2);
    let passages: usize = hits
        .iter()
        .filter(|hit| hit.source.as_deref() == Some("ice"))
        .map(|hit| 1 + hit.merged.len())
        .sum();
    assert_eq!(passages, 2);
    assert!(
        hits.iter()
            .any(|hit| hit.source.as_deref() == Some("other"))
    );

    let hits = search(5);
    let ice = hits
        .iter()
        .find(|hit| hit.source.as_deref() == Some("ice"))
        .unwrap();
    assert_eq!(ice.merged.len(), 4);
    assert_eq!(ice.text, text.trim());
}

#[test]
fn the_last_hit_is_cut_at_a_sentence() {
    let fixture = store();
    for n in 0..3 {
        fixture
            .store
            .put_document(&document(
                &format!("d{n}"),
                "",
                &paragraph("volcanoes", 500),
            ))
            .unwrap();
    }
    let hits = fixture
        .store
        .search(&Query::new("volcanoes").budget(700))
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!((hits[0].truncated, hits[1].truncated), (false, true));
    assert!(hits[1].text.ends_with("volcanoes."));
    let total: usize = hits.iter().map(|hit| hit.text.chars().count()).sum();
    assert!(total <= 700);

    // No room for a sentence: the second hit is left out, but the only one is shown in part.
    let first = hits[0].text.chars().count();
    let hits = fixture
        .store
        .search(&Query::new("volcanoes").budget(first + 10))
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = fixture
        .store
        .search(&Query::new("volcanoes").budget(12))
        .unwrap();
    assert_eq!(hits[0].text, "Sentence 1");
    assert!(
        fixture
            .store
            .search(&Query::new("volcanoes").budget(0))
            .unwrap()
            .is_empty()
    );
    assert!(
        fixture
            .store
            .search(&Query::new("volcanoes").limit(0))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn filters_restrict_every_channel() {
    let fixture = store();
    for (id, collection, at) in [("a", "work", 1), ("b", "home", 2), ("c", "work", 3)] {
        fixture
            .store
            .put_document(&Document {
                collection: Some(collection.into()),
                time: Some(day(at)),
                ..Document::new(id, "Painting the fence.")
            })
            .unwrap();
        fixture
            .store
            .observe(&[Observation {
                at: Some(day(at)),
                source: Some(Origin::Source(id.into())),
                ..Observation::new("Fence", "painted_in", Object::value(collection))
            }])
            .unwrap();
    }
    fixture
        .store
        .put_turns("chat", &[turn("user", day(4), "The fence again.")])
        .unwrap();
    let search = |filter: Filter| {
        let mut found = references(
            &fixture
                .store
                .search(&Query::new("fence").filter(filter))
                .unwrap(),
        );
        found.sort();
        found
    };
    let all = [
        "doc:a#0",
        "doc:b#0",
        "doc:c#0",
        "entity:Fence",
        "turn:chat#0",
    ];
    assert_eq!(search(Filter::default()), all);
    assert_eq!(
        search(Filter {
            kinds: vec![ItemKind::Turn],
            ..Filter::default()
        }),
        ["turn:chat#0"]
    );
    let work = Filter {
        collections: vec!["work".into()],
        ..Filter::default()
    };
    assert_eq!(search(work.clone()), ["doc:a#0", "doc:c#0", "entity:Fence"]);
    let card = fixture
        .store
        .search(&Query::new("fence").filter(work))
        .unwrap();
    let card = card
        .iter()
        .find(|hit| hit.kind == ItemKind::Entity)
        .unwrap();
    assert!(!card.text.contains("home"), "{}", card.text);
    assert_eq!(
        search(Filter {
            exclude_sources: vec!["a".into(), "chat".into()],
            ..Filter::default()
        }),
        ["doc:b#0", "doc:c#0", "entity:Fence"]
    );
    assert_eq!(
        search(Filter {
            after: Some(day(2)),
            before: Some(day(3)),
            ..Filter::default()
        }),
        ["doc:b#0", "entity:Fence"]
    );
    assert!(
        search(Filter {
            collections: vec!["none".into()],
            ..Filter::default()
        })
        .is_empty()
    );
}

#[test]
fn the_graph_leads_from_a_name_to_the_text() {
    let fixture = small_store();
    let entity = Entity {
        aliases: vec!["Olin".into()],
        ..Entity::new("person:olin", "Olin Marsh")
    };
    fixture.store.put_entity(&entity).unwrap();
    fixture
        .store
        .observe(&[Observation {
            at: Some(day(2)),
            source: Some(Origin::Item("doc:garden#0".parse().unwrap())),
            ..Observation::new("person:olin", "grows", Object::value("tomatoes"))
        }])
        .unwrap();
    let graph = Channels {
        graph: true,
        ..Channels::NONE
    };
    let hits = fixture
        .store
        .search(&only(graph, "What is Olin up to?"))
        .unwrap();
    assert_eq!(references(&hits), ["entity:person:olin", "doc:garden#0"]);
    assert_eq!(hits[0].text, "Olin Marsh grows tomatoes (2026-01-02)");
    assert_eq!(hits[1].channels, [Channel::Graph]);

    // Unasked, the passage would need a word of the query.
    let strict = Query::new("What is Olin up to?").mode(Mode::Inject);
    assert_eq!(
        references(&fixture.store.search(&strict).unwrap()),
        ["entity:person:olin"]
    );

    let lexical = Channels {
        lexical: true,
        ..Channels::NONE
    };
    assert!(
        fixture
            .store
            .search(&only(lexical, "What is Olin up to?"))
            .unwrap()
            .is_empty()
    );
}

fn with_vectors() -> Fixture {
    let fixture = small_store();
    let vectors: Vec<_> = [
        ("doc:retries#0", [1.0, 0.0, 0.0]),
        ("doc:export#0", [0.6, 0.8, 0.0]),
        ("doc:garden#0", [0.0, 0.0, 1.0]),
    ]
    .into_iter()
    .map(|(reference, vector)| PassageVector {
        reference: reference.parse().unwrap(),
        part: 0,
        vector: vector.to_vec(),
    })
    .collect();
    fixture.store.put_vectors("toy", &vectors).unwrap();
    fixture
}

#[test]
fn vectors_find_what_shares_no_word() {
    let fixture = with_vectors();
    let dense = Channels {
        dense: true,
        ..Channels::NONE
    };
    let query = only(dense, "charging the card again").vector(vec![2.0, 0.0, 0.0]);
    let hits = fixture.store.search(&query).unwrap();
    assert_eq!(references(&hits), ["doc:retries#0", "doc:export#0"]);
    assert!((hits[1].scores.similarity.unwrap() - 0.6).abs() < 1e-6);
    // The strict gate needs a closer match.
    let strict = query.clone().mode(Mode::Inject);
    let strict = Query {
        min_similarity: Some(0.7),
        ..strict
    };
    assert_eq!(
        references(&fixture.store.search(&strict).unwrap()),
        ["doc:retries#0"]
    );

    let wrong = Query::new("x").vector(vec![1.0]);
    assert!(matches!(
        fixture.store.search(&wrong),
        Err(Error::DimensionMismatch {
            expected: 3,
            given: 1
        })
    ));
    assert!(
        fixture
            .store
            .search(&Query::new("x").vector(vec![0.0; 3]))
            .is_err()
    );
    // Without stored vectors there is nothing to compare with.
    assert!(small_store().store.search(&wrong).unwrap().is_empty());
}

#[test]
fn channels_that_agree_win() {
    let fixture = with_vectors();
    for fusion in [
        Fusion::default(),
        Fusion::Weighted {
            weights: memoryd::ChannelWeights::default(),
        },
    ] {
        // Words point to the export and its chat, the vector to retries and the export.
        let query = Query {
            fusion,
            ..Query::new("invoice nightly").vector(vec![0.9, 0.5, 0.0])
        };
        let hits = fixture.store.search(&query).unwrap();
        assert_eq!(hits[0].reference.to_string(), "doc:export#0", "{fusion:?}");
        assert_eq!(hits[0].channels, [Channel::Lexical, Channel::Dense]);
        assert!(hits.len() >= 3);
    }
    let bad = Query {
        fusion: Fusion::Rrf {
            k: f64::NAN,
            weights: memoryd::ChannelWeights::default(),
        },
        ..Query::new("invoice")
    };
    assert!(fixture.store.search(&bad).is_err());
}

#[test]
fn newer_wins_among_equals() {
    let fixture = store();
    for (id, at) in [("old", 1), ("new", 9), ("mid", 5)] {
        fixture
            .store
            .put_document(&Document {
                time: Some(day(at)),
                ..Document::new(id, "Wifi password hint.")
            })
            .unwrap();
    }
    assert_eq!(fixture.references("wifi")[0], "doc:new#0");
    let query = only(
        Channels {
            recency: false,
            ..Channels::default()
        },
        "wifi",
    );
    assert_eq!(
        fixture.store.search(&query).unwrap()[0]
            .reference
            .to_string(),
        "doc:old#0"
    );
}

#[test]
fn recent_sources_come_on_request() {
    let fixture = small_store();
    let query = Query {
        recent: 2,
        ..Query::new("trellis")
    };
    let hits = fixture.store.search(&query).unwrap();
    // The chat is the newest; its last turn is shown.
    assert_eq!(references(&hits)[..2], ["doc:garden#0", "turn:chat#1"]);
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[1].channels, [Channel::Recency]);
    let nothing = Query {
        recent: 1,
        ..Query::new("")
    };
    assert_eq!(
        references(&fixture.store.search(&nothing).unwrap()),
        ["turn:chat#1"]
    );
}

#[test]
fn languages_can_be_chosen_and_changed() {
    let fixture = common::store_with(Options {
        languages: vec![Language::German, Language::English],
        ..Options::default()
    });
    fixture
        .store
        .put_document(&Document::new("de", "Die Häuser am Fluss wurden verkauft."))
        .unwrap();
    fixture
        .store
        .put_document(&Document::new(
            "en",
            "The meetings about houses were moved.",
        ))
        .unwrap();
    assert_eq!(fixture.references("Haus"), ["doc:de#0"]);
    assert_eq!(fixture.references("hauser"), ["doc:de#0"]);
    assert_eq!(fixture.references("meeting"), ["doc:en#0"]);

    fixture.store.set_languages(&[Language::English]).unwrap();
    assert_eq!(
        fixture.store.stats().unwrap().languages,
        [Language::English]
    );
    assert_eq!(fixture.references("house"), ["doc:en#0"]);
    // The index was built again with the new rules, so entries can still be removed.
    fixture.store.delete_source("de").unwrap();
    assert!(fixture.search("Fluss").is_empty());
    assert_eq!(fixture.rows(), (1, 1, 0));
}
