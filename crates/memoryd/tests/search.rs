mod common;

use common::{Fixture, day, document, paragraph, references, store, store_with, turn};
use memoryd::{
    Channel, Channels, Document, Entity, Error, Filter, Fusion, ItemKind, Language, Mode,
    ModelError, Object, Observation, Options, Origin, PassageVector, Query, Reference, Reranker,
    Tuning, Turn,
};
use proptest::prelude::*;
use serde_json::json;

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
    assert!(hit.scores.evidence.unwrap() > 0.6);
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
            let hits = fixture.store.search(Query::new(text).mode(mode)).unwrap();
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
                .search(Query::new(text).mode(Mode::Inject))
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

/// One word asks for one word, whether it is in one passage or in many, in a small store or a large one, in a short turn
/// or in a long note.
#[test]
fn evidence_is_the_same_for_every_size_of_store_and_passage() {
    for (count, every) in [(40, 40), (400, 20), (3000, 20), (3000, 5)] {
        let fixture = store();
        let documents: Vec<_> = (0..count)
            .map(|n| {
                let word = if n % every == 0 { "heron" } else { "boat" };
                let filler = if n % 2 == 0 {
                    paragraph("tides", 800)
                } else {
                    String::new()
                };
                document(
                    &format!("d{n}"),
                    "",
                    &format!("Entry {n} on the {word}. {filler}"),
                )
            })
            .collect();
        fixture.store.put_documents(&documents).unwrap();
        let hits = fixture.search("heron");
        assert!(!hits.is_empty(), "{count} {every}");
        for hit in hits {
            assert_eq!(hit.scores.evidence, Some(1.0));
        }
        assert!(fixture.search("submarine").is_empty());
    }
}

#[test]
fn unknown_words_lower_the_evidence() {
    let fixture = small_store();
    let mut tuning = Tuning::default();
    tuning.evidence_terms = 3;
    let options = Options::default().tuning(tuning);
    let store = memoryd::Store::open(fixture.path(), options).unwrap();
    let evidence = |text: &str| {
        let query = Query::new(text).min_evidence(0.0);
        store.search(&query).unwrap()[0].scores.evidence.unwrap()
    };
    assert_eq!(evidence("trellis"), 1.0);
    let half = evidence("trellis submarine");
    assert!((half - 0.5).abs() < 0.01, "{half}");
    // A long text does not have to be matched in full.
    let page = "trellis submarine opera violin planet volcano gondola sextant";
    assert!(evidence(page) > 0.3);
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
    // Alone, a word that is everywhere is all there is to go by when somebody asks. Unasked it says nothing.
    assert!(!fixture.search("harbour").is_empty());
    let unasked = Query::new("harbour").mode(Mode::Inject);
    assert!(fixture.store.search(unasked).unwrap().is_empty());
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
            budget: None,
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
        .search(Query::new("volcanoes").budget(700))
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
        .search(Query::new("volcanoes").budget(first + 10))
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = fixture
        .store
        .search(Query::new("volcanoes").budget(12))
        .unwrap();
    assert_eq!(hits[0].text, "Sentence 1");
    assert!(
        fixture
            .store
            .search(Query::new("volcanoes").budget(0))
            .unwrap()
            .is_empty()
    );
    assert!(
        fixture
            .store
            .search(Query::new("volcanoes").limit(0))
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
                .search(Query::new("fence").filter(filter))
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
        .search(Query::new("fence").filter(work))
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
        .search(only(graph, "What is Olin up to?"))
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
            .search(only(lexical, "What is Olin up to?"))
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
    let found = |query: &Query| references(&fixture.store.search(query).unwrap());
    // Who asks gets the nearest there are.
    let hits = fixture.store.search(&query).unwrap();
    assert_eq!(references(&hits)[..2], ["doc:retries#0", "doc:export#0"]);
    assert!((hits[1].scores.similarity.unwrap() - 0.6).abs() < 1e-6);
    assert_eq!(found(&query.clone().min_similarity(0.7)), ["doc:retries#0"]);
    assert!(found(&query.clone().min_similarity(1.1)).is_empty());

    // How similar unrelated texts are depends on the model, so somebody has to say what is enough without being asked:
    // the store, its options or the query, and each goes before the one before it.
    let query = query.mode(Mode::Inject);
    assert!(found(&query).is_empty());
    fixture.store.set_min_similarity(Some(0.35)).unwrap();
    assert_eq!(found(&query), ["doc:retries#0", "doc:export#0"]);
    let mut tuning = Tuning::default();
    tuning.inject_similarity = Some(0.7);
    let options = Options::default().tuning(tuning);
    let tuned = memoryd::Store::open(fixture.path(), options).unwrap();
    assert_eq!(
        references(&tuned.search(&query).unwrap()),
        ["doc:retries#0"]
    );
    let query = query.min_similarity(0.35);
    assert_eq!(tuned.search(query).unwrap().len(), 2);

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
            .search(Query::new("x").vector(vec![0.0; 3]))
            .is_err()
    );
    // Without stored vectors there is nothing to compare with.
    assert!(small_store().store.search(&wrong).unwrap().is_empty());
}

#[test]
fn channels_that_agree_win() {
    let fixture = with_vectors();
    for fusion in [Fusion::rrf(), Fusion::weighted()] {
        // Words point to the export and its chat, the vector to retries and the export.
        let query = Query {
            fusion,
            ..Query::new("invoice nightly")
                .vector(vec![0.9, 0.5, 0.0])
                .min_similarity(0.35)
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

#[test]
fn a_cut_keeps_the_best_passage() {
    let fixture = store();
    let filler = |word: &str, count: usize| {
        format!("The {word} committee discussed ordinary matters and nothing was decided. ")
            .repeat(count)
    };
    let text = format!(
        "# First\n\nThe zeppelin came up once. {}\n\n\
         # Second\n\nThe zeppelin password rotation happens every ninety days. {}",
        filler("first", 9),
        filler("second", 9)
    );
    fixture
        .store
        .put_document(&Document::new("doc", text))
        .unwrap();
    let search = |budget| {
        let query = Query::new("zeppelin password rotation").budget(budget);
        let mut hits = fixture.store.search(&query).unwrap();
        assert_eq!(hits.len(), 1);
        hits.remove(0)
    };
    assert_eq!(search(4000).merged.len(), 1);
    for (budget, truncated) in [(1000, false), (300, true)] {
        let hit = search(budget);
        assert_eq!(hit.reference.to_string(), "doc:doc#1");
        assert!(hit.text.contains("ninety days"), "{budget}: {}", hit.text);
        assert!(hit.merged.is_empty());
        assert_eq!(hit.truncated, truncated);
    }
}

#[test]
fn the_stem_itself_beats_a_longer_word() {
    let mut tuning = Tuning::default();
    tuning.min_prefix_chars = Some(4);
    let fixture = common::store_with(Options::default().tuning(tuning));
    let notes = [
        ("longer", "The retrieval is slow."),
        ("same", "The retry is slow."),
    ];
    for (id, text) in notes {
        fixture.store.put_document(&document(id, "", text)).unwrap();
    }
    let hits = fixture.search("retries");
    assert_eq!(references(&hits), ["doc:same#0", "doc:longer#0"]);
    assert_eq!(hits[0].scores.evidence, Some(1.0));
    assert_eq!(hits[1].scores.evidence, Some(0.5));

    let mut tuning = Tuning::default();
    tuning.min_prefix_chars = None;
    let options = Options::default().tuning(tuning);
    let exact = memoryd::Store::open(fixture.path(), options).unwrap();
    let hits = exact.search(Query::new("retries")).unwrap();
    assert_eq!(references(&hits), ["doc:same#0"]);
}

#[test]
fn the_author_of_a_turn_is_searched_but_is_no_evidence() {
    let fixture = store();
    let say = |author: &str, text: &str| turn("user", day(2), text).author(author);
    let turns = [
        say("Tess Marlow", "The retries cost too much."),
        say("Olin", "I like the retries."),
        say("Tess Marlow", "Lunch is ready."),
        say("Olin", "Tess is late."),
    ];
    fixture.store.put_turns("chat", &turns).unwrap();
    let query = Query::new("What did Tess say about retries?").per_source(2);
    assert_eq!(
        references(&fixture.store.search(&query).unwrap()),
        ["turn:chat#0", "turn:chat#1"]
    );
    assert_eq!(fixture.references("Marlow"), Vec::<String>::new());
    // Somebody else's turn that names her is about her.
    assert_eq!(fixture.references("Tess")[0], "turn:chat#3");
}

/// A word is not left out because the name of whoever wrote it starts with it or is the same.
#[test]
fn a_word_of_a_text_counts_when_it_is_like_the_name_of_its_author() {
    let found = |fixture: &Fixture, word: &str| {
        let mut query = Query::new(word);
        query.channels.neighbours = false;
        fixture.store.search(query).unwrap()
    };
    for (language, text, author, words) in [
        (
            Language::German,
            "Der Müll wird Dienstag abgeholt.",
            "Jörg Müller",
            ["Müll", "müll"],
        ),
        (
            Language::German,
            "Der Bäcker hat zu.",
            "Anna Bäcker",
            ["Bäcker", "Baecker"],
        ),
        (
            Language::English,
            "The baker is closed.",
            "Ann Baker",
            ["baker", "bakers"],
        ),
        (
            Language::English,
            "The gardening club meets.",
            "Tom Gardeningson",
            ["gardening", "club"],
        ),
        (
            Language::French,
            "Le berger est au village.",
            "Luc Berger",
            ["berger", "village"],
        ),
        (
            Language::Swedish,
            "Flickan heter Berg och bor vid ett berg.",
            "Ulla Berg",
            ["berg", "flickan"],
        ),
    ] {
        let fixture = store_with(Options::default().languages([language]));
        let turns = [
            turn("user", day(1), text).author(author),
            turn("user", day(1), "12 34").author(author),
        ];
        fixture.store.put_turns("chat", &turns).unwrap();
        for word in words {
            // The other turn has the name too, and nothing that was said.
            let hits = found(&fixture, word);
            assert_eq!(references(&hits), ["turn:chat#0"], "{word}");
            assert_eq!(hits[0].scores.evidence, Some(1.0), "{word}");
        }
    }
    // Words that FTS5 splits take another way, and so does a word that is in a very great many texts.
    let mut tuning = Tuning::default();
    tuning.max_matches = 0;
    let fixture = store_with(Options::default().tuning(tuning));
    let turns = [
        turn("user", day(1), "दिल्ली बड़ा शहर है").author("दिल्ली"),
        turn("user", day(1), "12 34").author("दिल्ली"),
        turn("user", day(1), "The baker is closed.").author("Ann Baker"),
        turn("user", day(1), "56 78").author("Ann Baker"),
    ];
    fixture.store.put_turns("chat", &turns).unwrap();
    assert_eq!(references(&found(&fixture, "दिल्ली")), ["turn:chat#0"]);
    assert_eq!(
        references(&found(&fixture, "closed baker")),
        ["turn:chat#2"]
    );
}

/// Facts that only say who wrote what must not push turns of that person in front of the answer.
#[test]
fn a_name_in_a_question_does_not_bring_everything_about_it() {
    let fixture = store();
    let turns: Vec<Turn> = [
        "The greenhouse needs new glass.",
        "Lunch at noon?",
        "I am late.",
        "The bus was full.",
    ]
    .iter()
    .map(|text| turn("user", day(2), text).author("Tess"))
    .collect();
    let stored = fixture.store.put_turns("chat", &turns).unwrap();
    fixture
        .store
        .put_entity(&Entity::new("tess", "Tess"))
        .unwrap();
    let said: Vec<_> = stored
        .references
        .iter()
        .map(|reference| {
            Observation::new("tess", "wrote_in", Object::value("chat"))
                .source(Origin::Item(reference.clone()))
        })
        .collect();
    fixture.store.observe(&said).unwrap();
    let question = "What did Tess say about the greenhouse?";
    let alone = |text: &str| {
        let channels = Channels {
            neighbours: false,
            ..Channels::default()
        };
        let query = Query {
            channels,
            ..Query::new(text)
        };
        fixture.store.search(query).unwrap()
    };
    assert_eq!(references(&alone(question)), ["turn:chat#0"]);

    // A fact that shares a word with the question finds its passage and the entity, which comes last.
    let fact = Observation::new("tess", "repairs", Object::value("the glasshouse"))
        .source(Origin::Item(stored.references[3].clone()));
    fixture.store.observe(&[fact]).unwrap();
    let hits = alone("What does Tess repair in the greenhouse?");
    assert_eq!(
        references(&hits),
        ["turn:chat#0", "turn:chat#3", "entity:tess"]
    );
    assert!(hits[2].text.starts_with("Tess repairs the glasshouse"));
    assert!(!hits[2].text.contains("wrote_in"));
    // Asked for by name alone, the entity comes first with everything.
    let hits = fixture.search("Who is Tess?");
    assert_eq!(hits[0].reference.to_string(), "entity:tess");
    assert!(hits[0].text.contains("wrote_in"));
}

#[test]
fn a_time_window_cuts_through_a_conversation() {
    let fixture = store();
    let turns: Vec<Turn> = (1..=9)
        .map(|n| turn("user", day(n), &format!("Report {n} on the lighthouse.")))
        .collect();
    fixture.store.put_turns("log", &turns).unwrap();
    fixture
        .store
        .put_document(&document("note", "", "The lighthouse is white."))
        .unwrap();
    let search = |filter: Filter| {
        let query = Query::new("lighthouse").filter(filter).per_source(9);
        let mut found = references(&fixture.store.search(&query).unwrap());
        found.sort();
        found
    };
    let window = Filter::default().after(day(3)).before(day(5));
    assert_eq!(search(window.clone()), ["turn:log#2", "turn:log#3"]);
    assert!(search(window.exclude_sources(["log"])).is_empty());
    let start = Filter::default().before(day(2));
    assert_eq!(search(start), ["doc:note#0", "turn:log#0"]);
}

#[test]
fn a_long_source_does_not_hide_the_others() {
    let fixture = store();
    let turns: Vec<_> = (0..1500)
        .map(|n| {
            Turn::new(
                "user",
                if n % 5 == 0 {
                    "The lantern."
                } else {
                    "The boat."
                },
            )
        })
        .collect();
    fixture.store.put_turns("long", &turns).unwrap();
    fixture
        .store
        .put_document(&document(
            "other",
            "",
            &format!("A lantern. {}", paragraph("fog", 700)),
        ))
        .unwrap();
    assert!(
        fixture
            .references("lantern")
            .contains(&"doc:other#0".to_owned())
    );
}

#[test]
fn the_work_of_a_search_can_be_bounded() {
    let mut tuning = Tuning::default();
    tuning.max_matches = 3;
    let fixture = common::store_with(Options::default().tuning(tuning));
    let text = |n: usize| match n {
        0 => "amber basalt cedar",
        1 | 2 => "basalt cedar",
        _ => "cedar",
    };
    let documents: Vec<_> = (0..8)
        .map(|n| document(&format!("d{n}"), "", text(n)))
        .collect();
    fixture.store.put_documents(&documents).unwrap();
    // The rarest term fits. The others find nothing on their own, but still count where it is.
    let hits = fixture.search("cedar basalt amber");
    assert_eq!(references(&hits), ["doc:d0#0"]);
    assert_eq!(hits[0].scores.evidence, Some(1.0));
    // A single term is always searched.
    assert_eq!(fixture.search("cedar").len(), 8);
}

#[test]
fn extreme_numbers_are_no_problem() {
    let fixture = small_store();
    let query = Query::new("trellis")
        .recent(usize::MAX)
        .limit(Query::MAX_LIMIT)
        .per_source(usize::MAX)
        .budget(usize::MAX);
    assert_eq!(fixture.store.search(&query).unwrap().len(), 5);
    assert_eq!(
        fixture
            .store
            .search(query.clone().no_budget())
            .unwrap()
            .len(),
        5
    );
    assert!(matches!(
        fixture.store.search(query.limit(Query::MAX_LIMIT + 1)),
        Err(Error::InvalidInput { field, .. }) if field == "query.limit"
    ));
}

#[test]
fn a_query_in_json_may_be_partial_but_not_misspelt() {
    let parse = |json: &str| serde_json::from_str::<Query>(json);
    let query = parse(r#"{"text":"a","fusion":{"rrf":{"k":20}},"filter":{"kinds":["turn"]}}"#);
    let expected = Query::new("a")
        .fusion(Fusion::rrf().k(20.0))
        .filter(Filter::default().kinds([ItemKind::Turn]));
    assert_eq!(query.unwrap(), expected);
    assert_eq!(
        parse(r#"{"fusion":{"weighted":{"weights":{"dense":2.0}}}}"#)
            .unwrap()
            .fusion,
        Fusion::weighted().weights(memoryd::ChannelWeights {
            dense: 2.0,
            ..memoryd::ChannelWeights::DEFAULT
        })
    );
    for wrong in [
        r#"{"tetx":"a"}"#,
        r#"{"filter":{"collection":["a"]}}"#,
        r#"{"channels":{"lexcal":true}}"#,
        r#"{"fusion":{"rrf":{"kk":20}}}"#,
        r#"{"fusion":{"rrf":{"weights":{"grpah":1}}}}"#,
    ] {
        assert!(parse(wrong).is_err(), "{wrong}");
    }
}

/// Scores by the number of words, and remembers what it was asked.
#[derive(Default)]
struct Longest(std::cell::RefCell<Vec<String>>);

impl Reranker for Longest {
    fn score(&self, _: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        self.0.borrow_mut().extend_from_slice(passages);
        let words = |text: &String| text.split_whitespace().count() as f64;
        Ok(passages.iter().map(words).collect())
    }
}

#[test]
fn a_reranker_orders_the_first_passages_and_adds_none() {
    let fixture = store();
    let texts = [
        "Heron.",
        "A heron nests.",
        "The heron is by the pond again.",
        "Nothing about birds.",
    ];
    let turns = texts.map(|text| turn("user", common::day(1), text).author("Mira"));
    fixture.store.put_turns("pond", &turns).unwrap();
    let plain = references(&fixture.search("heron"));
    assert_eq!(plain.len(), 4);
    let reranked = |depth, budget| {
        let model = Longest::default();
        let query = Query::new("heron").budget(budget);
        let hits = fixture.store.search_reranked(query, &model, depth).unwrap();
        (hits, model.0.into_inner())
    };
    let (hits, seen) = reranked(10, 4000);
    assert_eq!(
        references(&hits)[..3],
        ["turn:pond#2", "turn:pond#1", "turn:pond#3"]
    );
    assert_eq!(hits[0].scores.reranked, Some(8.0));
    assert!(seen.contains(&"Mira: A heron nests.".to_owned()));
    // The new order decides what gets into the budget.
    assert_eq!(references(&reranked(10, 31).0), ["turn:pond#2"]);
    // What it was not given stays behind, in its old order.
    let (hits, seen) = reranked(1, 4000);
    assert_eq!((references(&hits), seen.len()), (plain.clone(), 1));
    assert_eq!(hits[1].scores.reranked, None);
    assert_eq!(references(&reranked(0, 4000).0), plain);
}

#[test]
fn a_reranker_has_to_score_everything() {
    struct Fixed(Vec<f64>);
    impl Reranker for Fixed {
        fn score(&self, _: &str, _: &[String]) -> Result<Vec<f64>, ModelError> {
            Ok(self.0.clone())
        }
    }
    let fixture = small_store();
    for scores in [vec![], vec![f64::NAN; fixture.search("trellis").len()]] {
        let failed = fixture.store.search_reranked("trellis", &Fixed(scores), 50);
        assert!(matches!(failed, Err(Error::Model(_))));
    }
    // It is not asked about nothing.
    let nothing = fixture
        .store
        .search_reranked("zeppelin", &Fixed(vec![1.0]), 50);
    assert!(nothing.unwrap().is_empty());
}

#[test]
fn collections_can_be_found_by_their_prefix() {
    let fixture = store();
    for (id, collection) in [
        ("a", "mira"),
        ("b", "mira/planner"),
        ("c", "mira/planner/run-1"),
        ("d", "mirabel"),
        ("e", "mira0"),
        ("f", "bram"),
    ] {
        let note = document(id, "", "A trellis.").collection(collection);
        fixture.store.put_document(&note).unwrap();
    }
    fixture
        .store
        .put_document(&document("g", "", "A trellis."))
        .unwrap();
    let found = |filter: Filter| {
        let listed = fixture.store.sources(&filter, 10).unwrap();
        let mut listed: Vec<_> = listed.into_iter().map(|source| source.id).collect();
        listed.sort();
        let hits = fixture.store.search(Query::new("trellis").filter(filter));
        let mut hits: Vec<_> = hits
            .unwrap()
            .into_iter()
            .filter_map(|hit| hit.source)
            .collect();
        hits.sort();
        assert_eq!(hits, listed);
        listed.join("")
    };
    let below = |prefix: &str| Filter::default().collection_prefixes([prefix]);
    assert_eq!(found(below("mira")), "abc");
    assert_eq!(found(below("mira/")), "abc");
    assert_eq!(found(below("mira/planner")), "bc");
    assert_eq!(found(below("mir")), "");
    assert_eq!(found(below("mira/planner").collections(["bram"])), "bcf");
    let names = |filter| -> Vec<(String, usize)> {
        let found = fixture.store.collections(&filter).unwrap();
        found.into_iter().map(|c| (c.name, c.sources)).collect()
    };
    assert_eq!(
        names(below("mira/planner")),
        [("mira/planner".into(), 1), ("mira/planner/run-1".into(), 1)]
    );
    assert_eq!(names(Filter::default()).len(), 6);
}

#[test]
fn metadata_is_a_filter() {
    let fixture = store();
    let store = &fixture.store;
    for (id, metadata) in [
        ("a", json!({"user": "mira", "n": 1})),
        ("b", json!({"user": "mira", "n": 2})),
        ("c", json!({"user": null})),
        ("d", json!("mira")),
        ("e", json!(null)),
    ] {
        let note = document(id, "", "A trellis.").metadata(metadata);
        store.put_document(&note).unwrap();
    }
    let chat = memoryd::Conversation::new("chat").metadata(json!({"user": "mira"}));
    let turns = [
        turn("user", day(1), "A trellis?"),
        turn("user", day(2), "Bram wants a trellis.").metadata(json!({"user": "bram"})),
        turn("tool", day(3), "A trellis was found.").metadata(json!({"call": "c-1"})),
    ];
    store.put_turns(chat, &turns).unwrap();
    let found = |filter: Filter| {
        let query = Query::new("trellis").filter(filter);
        let mut found = references(&store.search(query).unwrap());
        found.sort();
        found
    };
    let of = |user: &str| Filter::default().metadata("user", user);
    assert_eq!(
        found(of("mira")),
        ["doc:a#0", "doc:b#0", "turn:chat#0", "turn:chat#2"]
    );
    assert_eq!(found(of("bram")), ["turn:chat#1"]);
    assert_eq!(found(of("mira").metadata("n", 2)), ["doc:b#0"]);
    assert_eq!(found(of("mira").metadata("call", "c-1")), ["turn:chat#2"]);
    assert_eq!(found(of("mira").after(day(3))), ["turn:chat#2"]);
    assert_eq!(
        found(Filter::default().metadata("user", json!(null))),
        ["doc:c#0"]
    );
    // A listing looks at the sources themselves.
    let listed = store.sources(&of("mira"), 2).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(store.sources(&of("mira"), 10).unwrap().len(), 3);

    // Facts pass with the turn they were found in.
    let from = |n: u32| {
        Origin::Item(Reference::Turn {
            source: "chat".into(),
            n,
        })
    };
    let facts = [
        Observation::new("Olin", "likes", Object::value("figs")).source(from(0)),
        Observation::new("Olin", "likes", Object::value("plums")).source(from(1)),
    ];
    store.observe(&facts).unwrap();
    let hits = store.search(Query::new("Olin").filter(of("bram"))).unwrap();
    let card = hits
        .iter()
        .find(|hit| hit.kind == ItemKind::Entity)
        .unwrap();
    assert!(card.text.contains("plums") && !card.text.contains("figs"));
}

#[test]
fn a_long_turn_is_judged_as_a_whole() {
    let fixture = store();
    let middle = paragraph("tides", 3000);
    let both = format!("The zeppelin was late.\n\n{middle}The harbour was full.");
    let first = format!("The zeppelin was late.\n\n{middle}The market was full.");
    let last = format!("The tram was late.\n\n{middle}The harbour was full.");
    for (id, text) in [("first", &first), ("both", &both), ("last", &last)] {
        fixture
            .store
            .put_turns(id, &[turn("user", day(1), text)])
            .unwrap();
    }
    let hits = fixture.search("zeppelin harbour");
    assert_eq!(hits[0].reference.to_string(), "turn:both#0");
    // Its pieces with the words are returned, not the text between them.
    assert!(hits[0].text.contains("zeppelin") && hits[0].text.contains("harbour"));
    assert!(hits[0].text.len() < both.len());
}

#[test]
fn an_answer_profits_from_its_question() {
    let fixture = store();
    let answer = "It is a deep ochre colour.";
    let alone = ["The weather is fine.", answer, "The tide is low."];
    let asked = ["Which colour did you paint the boathouse?", answer, "Good."];
    for (id, texts) in [("alone", alone), ("asked", asked)] {
        let turns = texts.map(|text| turn("user", day(1), text));
        fixture.store.put_turns(id, &turns).unwrap();
    }
    let hits = fixture.references("the colour of the boathouse");
    assert_eq!(hits[..3], ["turn:asked#0", "turn:asked#1", "turn:alone#1"]);
}

#[test]
fn a_time_in_the_question_prefers_what_is_from_then() {
    let fixture = store();
    for (id, at) in [
        ("january", "2026-01-20T12:00:00Z"),
        ("march", "2026-03-20T12:00:00Z"),
        ("april", "2026-04-03T12:00:00Z"),
        ("june", "2026-06-20T12:00:00Z"),
    ] {
        let turns = [turn("user", common::time(at), "We went to the regatta.")];
        fixture.store.put_turns(id, &turns).unwrap();
    }
    let found = |text: &str, dates| {
        let query = Query {
            channels: Channels {
                dates,
                ..Channels::default()
            },
            now: Some(common::time("2026-07-01T09:00:00Z")),
            ..Query::new(text)
        };
        references(&fixture.store.search(query).unwrap())
    };
    let march = found("Which regatta did we see in March?", true);
    // What was told shortly after comes next, and nothing is left out.
    assert_eq!(march[..2], ["turn:march#0", "turn:april#0"]);
    assert_eq!(march.len(), 4);
    assert_eq!(
        found("Which regatta did we see last month?", true)[0],
        "turn:june#0"
    );
    assert_eq!(
        found("Which regatta did we see in March?", false)[0],
        "turn:june#0"
    );
}

#[test]
fn confidence_follows_words_and_vectors() {
    let fixture = with_vectors();
    let confidence = |query: Query| {
        let hits = fixture.store.search(query).unwrap();
        hits.iter()
            .map(|hit| hit.scores.confidence)
            .collect::<Vec<_>>()
    };
    let words = confidence(Query::new("trellis zeppelin"));
    assert!(
        words
            .iter()
            .all(|confidence| confidence.is_some_and(|c| c < 0.2))
    );
    assert_eq!(confidence(Query::new("trellis"))[0], Some(0.5));
    // A vector counts once the store knows what similar means.
    let similar = || Query::new("zeppelin").vector(vec![1.0, 0.0, 0.0]).limit(1);
    let before = confidence(similar())[0];
    fixture.store.set_min_similarity(Some(0.7)).unwrap();
    assert!(confidence(similar())[0] > before);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn budget_and_limit_hold(
        texts in prop::collection::vec("([a-c]{1,3}[ .\n]{1,2}){1,400}", 1..8),
        budget in prop::option::of(0_usize..3000),
        limit in prop::option::of(0_usize..6),
        per_source in 1_usize..9,
    ) {
        let fixture = store();
        for (index, text) in texts.iter().enumerate() {
            if index % 2 == 0 {
                fixture.store.put_document(&Document::new(format!("d{index}"), text)).unwrap();
            } else {
                let turns = [turn("user", day(1), text), turn("user", day(2), "abc")];
                fixture.store.put_turns(format!("c{index}"), &turns).unwrap();
            }
        }
        let query = Query { budget, limit, ..Query::new("a b c abc aa").per_source(per_source) };
        let hits = fixture.store.search(query).unwrap();
        let chars = |hits: &[memoryd::Hit]| -> usize {
            hits.iter().map(|hit| hit.text.chars().count()).sum()
        };
        if let Some(budget) = budget {
            prop_assert!(chars(&hits) <= budget);
        } else {
            prop_assert!(hits.iter().all(|hit| !hit.truncated));
        }
        let most = limit.unwrap_or(if budget.is_none() { Query::DEFAULT_LIMIT } else { usize::MAX });
        prop_assert!(hits.len() <= most);
        for hit in &hits {
            let same = hits.iter().filter(|other| other.source == hit.source);
            let passages: usize = same.map(|other| 1 + other.merged.len()).sum();
            prop_assert!(hit.source.is_none() || passages <= per_source);
        }
        // Only the last hit is ever cut.
        let last = hits.len().saturating_sub(1);
        prop_assert!(hits[..last].iter().all(|hit| !hit.truncated));
    }
}

#[test]
fn an_answer_without_a_word_of_the_question_is_found_beside_it() {
    let fixture = store();
    let long = paragraph("the weather", 2000);
    let turns = [
        "How did the crew react to the new timetable?",
        "With a shrug.",
        "See you.",
    ];
    let turns = turns.map(|text| turn("user", day(1), text));
    fixture.store.put_turns("short", &turns).unwrap();
    let turns = ["Which timetable was it?", &long].map(|text| turn("user", day(1), text));
    fixture.store.put_turns("long", &turns).unwrap();

    let question = "the reaction of the crew to the timetable";
    let hits = fixture.search(question);
    let place = |reference: &str| {
        let found = references(&hits);
        found.iter().position(|hit| hit == reference).unwrap()
    };
    assert_eq!(place("turn:short#0"), 0);
    // A short turn needs its question more than a long one does.
    assert!(place("turn:short#1") < place("turn:long#1"));
    let answer = &hits[place("turn:short#1")];
    assert_eq!(answer.channels, [Channel::Neighbours]);
    assert_eq!(answer.scores.evidence, None);
    // What stands beside a turn that was only found this way is not looked at.
    assert!(!references(&hits).contains(&"turn:short#2".to_owned()));

    // A strict search and one with a threshold return only what is good enough itself.
    for query in [
        Query::new(question).min_evidence(0.1),
        Query::new("crew timetable").mode(Mode::Inject),
    ] {
        let hits = fixture.store.search(query).unwrap();
        assert!(!hits.is_empty() && hits.iter().all(|hit| hit.scores.evidence.is_some()));
    }
    // The filter holds for them too.
    let filter = Filter::default().before(day(1));
    let hits = fixture.store.search(Query::new(question).filter(filter));
    assert!(hits.unwrap().is_empty());
}

#[test]
fn a_turn_is_found_by_the_date_it_means() {
    let fixture = store();
    let at = |text: &str, at: &str| turn("user", common::time(at), text);
    let turns = [
        at("Fixed the roof last week.", "2022-05-03T12:00:00Z"),
        at("We saw a film last night.", "2022-05-02T12:00:00Z"),
        at("Let us meet next Friday.", "2022-05-02T12:01:00Z"),
    ];
    fixture.store.put_turns("chat", &turns).unwrap();
    fixture
        .store
        .put_document(&document("note", "", "Written last week."))
        .unwrap();
    let words = |text: &str| {
        let query = only(
            Channels {
                lexical: true,
                ..Channels::NONE
            },
            text,
        );
        references(&fixture.store.search(query).unwrap())
    };
    assert_eq!(words("April 2022")[0], "turn:chat#0");
    assert_eq!(words("1 May 2022")[0], "turn:chat#1");
    // It can be this Friday or the next one, and nobody knows when a sentence of a document was written.
    assert!(!words("May 2022").contains(&"turn:chat#2".to_owned()));
    assert!(words("December 2025 January 2026").is_empty());
    // The stored text stays what it was.
    assert_eq!(fixture.store.turns("chat").unwrap()[0].turn, turns[0]);
}
