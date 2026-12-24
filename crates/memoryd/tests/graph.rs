mod common;

use common::{Fixture, day, document, store, turn};
use memoryd::{
    Edge, Entity, Error, Item, Missing, NeighborQuery, Object, Observation, Origin, Reference,
    RelationKind, RelationSpec, Timestamp,
};
use serde_json::json;

fn fact(subject: &str, relation: &str, object: Object, at: Timestamp) -> Observation {
    Observation {
        at: Some(at),
        ..Observation::new(subject, relation, object)
    }
}

fn neighbors(fixture: &Fixture, entity: &str, at: Timestamp) -> Vec<Edge> {
    let query = NeighborQuery {
        at: Some(at),
        ..NeighborQuery::default()
    };
    fixture.store.neighbors(entity, &query).unwrap()
}

fn objects(edges: &[Edge]) -> Vec<&str> {
    edges
        .iter()
        .map(|edge| match &edge.object {
            Object::Entity(text) | Object::Value(text) => text.as_str(),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// A state observed out of order: Ellery until the 10th, Quillhaven until the 20th, Ellery again.
fn mover() -> Fixture {
    let fixture = store();
    fixture
        .store
        .declare_relation(&RelationSpec::state("lives_in"))
        .unwrap();
    for (at, city) in [
        (20, "Ellery"),
        (1, "Ellery"),
        (12, "Quillhaven"),
        (5, "Ellery"),
        (10, "Quillhaven"),
    ] {
        let observed = fixture
            .store
            .observe(&[fact("mira", "lives_in", Object::value(city), day(at))])
            .unwrap();
        assert_eq!(observed.added, 1);
    }
    fixture
}

#[test]
fn a_newer_state_closes_the_older_one() {
    let fixture = mover();
    let history = fixture.store.history("mira", "lives_in").unwrap();
    let periods: Vec<_> = history
        .iter()
        .map(|entry| {
            let edge = &entry.edge;
            (
                objects(std::slice::from_ref(edge))[0],
                edge.valid_from,
                edge.valid_to,
                edge.count,
            )
        })
        .collect();
    assert_eq!(
        periods,
        [
            ("Ellery", day(1), Some(day(10)), 2),
            ("Quillhaven", day(10), Some(day(20)), 2),
            ("Ellery", day(20), None, 1),
        ]
    );
    assert_eq!(history[0].observations[1].at, Some(day(5)));

    assert_eq!(
        objects(&neighbors(&fixture, "mira", day(11))),
        ["Quillhaven"]
    );
    assert_eq!(objects(&neighbors(&fixture, "mira", day(25))), ["Ellery"]);
    // Three days in, only the first observation had been made.
    assert_eq!(neighbors(&fixture, "mira", day(3))[0].count, 1);
    let before = "2025-12-31T00:00:00Z".parse().unwrap();
    assert!(neighbors(&fixture, "mira", before).is_empty());
}

#[test]
fn the_order_of_writing_does_not_matter() {
    let shuffled = mover();
    let ordered = store();
    ordered
        .store
        .declare_relation(&RelationSpec::state("lives_in"))
        .unwrap();
    let mut facts: Vec<_> = shuffled
        .store
        .history("mira", "lives_in")
        .unwrap()
        .into_iter()
        .flat_map(|entry| entry.observations)
        .collect();
    ordered.store.observe(&facts).unwrap();
    let reversed = store();
    reversed
        .store
        .declare_relation(&RelationSpec::state("lives_in"))
        .unwrap();
    facts.reverse();
    reversed.store.observe(&facts).unwrap();
    let expected = shuffled.store.history("mira", "lives_in").unwrap();
    assert_eq!(ordered.store.history("mira", "lives_in").unwrap(), expected);
    assert_eq!(
        reversed.store.history("mira", "lives_in").unwrap(),
        expected
    );
}

#[test]
fn events_add_up_and_fade() {
    let fixture = store();
    fixture
        .store
        .declare_relation(&RelationSpec::event("met", 10.0))
        .unwrap();
    fixture
        .store
        .observe(&[
            fact("mira", "met", Object::entity("tess"), day(1)),
            fact("mira", "met", Object::entity("tess"), day(11)),
            fact("mira", "met", Object::entity("olin"), day(21)),
        ])
        .unwrap();
    let edges = neighbors(&fixture, "mira", day(21));
    assert_eq!(objects(&edges), ["olin", "tess"]);
    assert!((edges[0].weight - 1.0).abs() < 1e-9);
    assert!((edges[1].weight - 0.75).abs() < 1e-9);
    assert_eq!((edges[1].count, edges[1].valid_to), (2, None));

    let earlier = neighbors(&fixture, "mira", day(11));
    assert_eq!(objects(&earlier), ["tess"]);
    assert!((earlier[0].weight - 1.5).abs() < 1e-9);

    // The other side sees the same edge.
    let seen = neighbors(&fixture, "tess", day(21));
    assert_eq!(seen[0], edges[1]);

    // Another half-life applies to what is stored already.
    fixture
        .store
        .declare_relation(&RelationSpec::event("met", 5.0))
        .unwrap();
    let edges = neighbors(&fixture, "mira", day(21));
    assert!((edges[1].weight - 0.3125).abs() < 1e-9);
}

#[test]
fn neighbors_can_be_limited() {
    let fixture = store();
    fixture
        .store
        .observe(&[
            fact("a", "knows", Object::entity("b"), day(1)),
            fact("a", "knows", Object::entity("c"), day(2)),
            fact("a", "likes", Object::value("tea"), day(3)),
        ])
        .unwrap();
    let query = NeighborQuery {
        relation: Some("knows".into()),
        limit: 1,
        ..NeighborQuery::default()
    };
    let edges = fixture.store.neighbors("a", &query).unwrap();
    assert_eq!(objects(&edges), ["c"]);
}

#[test]
fn an_undeclared_relation_is_an_event_until_it_is_declared() {
    let fixture = store();
    fixture
        .store
        .observe(&[
            fact("heron", "status", Object::value("planned"), day(1)),
            fact("heron", "status", Object::value("shipped"), day(2)),
        ])
        .unwrap();
    assert_eq!(neighbors(&fixture, "heron", day(3)).len(), 2);
    fixture
        .store
        .declare_relation(&RelationSpec::state("status"))
        .unwrap();
    assert_eq!(objects(&neighbors(&fixture, "heron", day(3))), ["shipped"]);
    assert_eq!(
        fixture.store.relations().unwrap(),
        [RelationSpec::state("status")]
    );
}

#[test]
fn the_same_observation_counts_once() {
    let fixture = store();
    let observation = fact("a", "knows", Object::entity("b"), day(1));
    let first = fixture
        .store
        .observe(std::slice::from_ref(&observation))
        .unwrap();
    assert_eq!(first.entities_created, ["a", "b"]);
    let second = fixture
        .store
        .observe(&[observation.clone(), observation])
        .unwrap();
    assert_eq!((second.added, second.unchanged), (0, 2));
    assert_eq!(fixture.store.stats().unwrap().observations, 1);
}

#[test]
fn deleting_a_source_reopens_the_state_before() {
    let fixture = store();
    fixture
        .store
        .declare_relation(&RelationSpec::state("status"))
        .unwrap();
    for (id, status, at) in [("a", "planned", 1), ("b", "shipped", 2)] {
        fixture.store.put_document(&document(id, id, id)).unwrap();
        fixture
            .store
            .observe(&[Observation {
                source: Some(Origin::Source(id.into())),
                ..fact("heron", "status", Object::value(status), day(at))
            }])
            .unwrap();
    }
    fixture.store.delete_source("b").unwrap();
    let edges = neighbors(&fixture, "heron", day(5));
    assert_eq!(objects(&edges), ["planned"]);
    assert_eq!(edges[0].valid_to, None);
}

#[test]
fn deleting_a_source_takes_its_share_of_an_event() {
    let fixture = store();
    fixture
        .store
        .put_document(&document("a", "a", "a"))
        .unwrap();
    fixture
        .store
        .observe(&[
            fact("mira", "met", Object::entity("tess"), day(1)),
            Observation {
                source: Some(Origin::Source("a".into())),
                ..fact("mira", "met", Object::entity("tess"), day(2))
            },
        ])
        .unwrap();
    fixture.store.delete_source("a").unwrap();
    let edges = neighbors(&fixture, "mira", day(2));
    assert_eq!((edges[0].count, edges[0].last_seen), (1, day(1)));
}

fn people() -> Fixture {
    let fixture = store();
    let entities = [
        Entity {
            kind: Some("person".into()),
            aliases: vec!["Miri".into(), "M. Halvorsen".into()],
            attrs: json!({"team": "core"}),
            ..Entity::new("person:mira", "Mira Halvorsen")
        },
        Entity {
            attrs: json!({"team": "other", "desk": 4}),
            ..Entity::new("person:mh", "MHalv")
        },
        Entity::new("person:will", "Will"),
        Entity::new("city:quill", "Quillhaven"),
        Entity::new("city:kyo", "京都"),
    ];
    for entity in &entities {
        fixture.store.put_entity(entity).unwrap();
    }
    fixture
}

fn linked(fixture: &Fixture, text: &str) -> Vec<(String, String)> {
    let mentions = fixture.store.link(text).unwrap();
    mentions
        .into_iter()
        .map(|mention| {
            let chars: Vec<char> = text.chars().collect();
            let slice: String = chars[mention.start..mention.end].iter().collect();
            assert_eq!(slice, mention.text);
            (mention.entity, mention.text)
        })
        .collect()
}

#[test]
fn names_are_linked_without_a_model() {
    let fixture = people();
    let pair = |id: &str, text: &str| (id.to_owned(), text.to_owned());
    assert_eq!(
        linked(&fixture, "Did MIRA HALVORSEN's train reach Quillhaven?"),
        [
            pair("person:mira", "MIRA HALVORSEN"),
            pair("city:quill", "Quillhaven")
        ]
    );
    assert_eq!(linked(&fixture, "ask miri"), [pair("person:mira", "miri")]);
    assert_eq!(linked(&fixture, "昨日京都へ"), [pair("city:kyo", "京都")]);
    // A name that is also a common word has to be written like the name.
    assert_eq!(
        linked(&fixture, "will Will come?"),
        [pair("person:will", "Will")]
    );
    assert!(linked(&fixture, "Mira without a surname").is_empty());
    assert!(linked(&fixture, "").is_empty());
}

#[test]
fn entities_are_found_by_name() {
    let fixture = people();
    let find = |query: &str| -> Vec<String> {
        let found = fixture.store.find_entities(query, 10).unwrap();
        found.into_iter().map(|entity| entity.id).collect()
    };
    assert_eq!(find("mira"), ["person:mira"]);
    assert_eq!(find("halvor"), ["person:mira"]);
    assert_eq!(find("mhalv"), ["person:mh"]);
    assert_eq!(find("m"), ["person:mira", "person:mh"]);
    assert!(find("alvorsen").is_empty());
    assert!(find("%").is_empty());
}

#[test]
fn a_merge_can_be_taken_back() {
    let fixture = people();
    fixture
        .store
        .observe(&[
            fact("person:mira", "met", Object::entity("person:will"), day(1)),
            fact("person:mh", "met", Object::entity("person:will"), day(2)),
            fact("person:will", "called", Object::entity("person:mh"), day(3)),
        ])
        .unwrap();
    let export = |fixture: &Fixture| {
        let mut out = Vec::new();
        fixture.store.export(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    let before = export(&fixture);
    let edges_before = neighbors(&fixture, "person:will", day(5));

    fixture.store.merge("person:mira", "person:mh").unwrap();
    let merged = fixture.store.entity("person:mh").unwrap();
    assert_eq!(merged.id, "person:mira");
    assert_eq!(merged.aliases, ["Miri", "M. Halvorsen", "MHalv"]);
    assert_eq!(merged.attrs, json!({"team": "core", "desk": 4}));
    assert_eq!(merged.merged, ["person:mh"]);
    let edges = neighbors(&fixture, "person:mira", day(5));
    assert_eq!(edges.len(), 2);
    assert_eq!(edges.iter().map(|edge| edge.count).sum::<u64>(), 3);
    assert_eq!(linked(&fixture, "MHalv")[0].0, "person:mira");
    // A new fact about the duplicate counts for the one that was kept.
    fixture
        .store
        .observe(&[fact(
            "person:mh",
            "met",
            Object::entity("person:will"),
            day(4),
        )])
        .unwrap();
    assert_eq!(
        neighbors(&fixture, "person:mira", day(5))
            .iter()
            .map(|edge| edge.count)
            .sum::<u64>(),
        4
    );

    for (keep, duplicate) in [
        ("person:mira", "person:mh"),
        ("person:mh", "person:mira"),
        ("person:will", "person:will"),
    ] {
        assert!(matches!(
            fixture.store.merge(keep, duplicate),
            Err(Error::InvalidInput { .. })
        ));
    }

    fixture.store.unmerge("person:mh").unwrap();
    assert_eq!(fixture.store.entity("person:mh").unwrap().id, "person:mh");
    let met = fixture.store.history("person:mh", "met").unwrap();
    assert_eq!(met[0].edge.count, 2);
    assert!(fixture.store.unmerge("person:mh").is_err());
    // Apart from the fact added in between, everything is as it was.
    let after = export(&fixture);
    let kept: Vec<_> = before
        .lines()
        .filter(|line| !line.contains("\"end\""))
        .collect();
    assert!(kept.iter().all(|line| after.contains(line)));
    let edges_after = neighbors(&fixture, "person:will", day(3));
    assert_eq!(edges_after.len(), edges_before.len());
}

#[test]
fn merges_of_merged_entities_keep_their_structure() {
    let fixture = store();
    for id in ["a", "b", "c"] {
        fixture.store.put_entity(&Entity::new(id, id)).unwrap();
    }
    fixture.store.merge("b", "c").unwrap();
    fixture.store.merge("a", "b").unwrap();
    assert_eq!(fixture.store.entity("c").unwrap().id, "a");
    fixture.store.unmerge("b").unwrap();
    assert_eq!(fixture.store.entity("c").unwrap().id, "b");
}

#[test]
fn an_entity_can_be_forgotten() {
    let fixture = people();
    fixture
        .store
        .observe(&[
            fact("person:mira", "met", Object::entity("guest"), day(1)),
            fact("person:will", "met", Object::entity("person:mh"), day(1)),
            fact("person:will", "met", Object::value("nobody"), day(1)),
        ])
        .unwrap();
    fixture.store.merge("person:mira", "person:mh").unwrap();
    let deleted = fixture.store.delete_entity("person:mira").unwrap();
    // The guest only existed because of the first fact.
    assert_eq!((deleted.observations, deleted.entities), (2, 3));
    for id in ["person:mira", "person:mh", "guest"] {
        assert!(matches!(fixture.store.entity(id), Err(Error::NotFound(_))));
    }
    assert_eq!(neighbors(&fixture, "person:will", day(2)).len(), 1);
}

#[test]
fn opening_an_entity_shows_its_facts() {
    let fixture = people();
    fixture
        .store
        .put_turns("chat", &[turn("user", day(1), "Met Mira in town.")])
        .unwrap();
    let reference: Reference = "turn:chat#0".parse().unwrap();
    fixture
        .store
        .observe(&[Observation {
            source: Some(Origin::Item(reference.clone())),
            ..fact(
                "person:mira",
                "seen_in",
                Object::entity("city:quill"),
                day(1),
            )
        }])
        .unwrap();
    let entity = "entity:person:mira".parse().unwrap();
    let Item::Entity(item) = fixture.store.open_item(&entity).unwrap() else {
        panic!("not an entity");
    };
    assert_eq!(item.entity.kind.as_deref(), Some("person"));
    assert_eq!(item.edges[0].object_name.as_deref(), Some("Quillhaven"));
    let history = fixture.store.history("person:mira", "seen_in").unwrap();
    assert_eq!(
        history[0].observations[0].source,
        Some(Origin::Item(reference))
    );
}

#[test]
fn bad_facts_are_errors_and_nothing_is_stored() {
    let fixture = store();
    let good = fact("a", "knows", Object::entity("b"), day(1));
    let unknown: Reference = "doc:nowhere#1".parse().unwrap();
    let entity: Reference = "entity:a".parse().unwrap();
    let bad = [
        Observation {
            weight: 0.0,
            ..good.clone()
        },
        Observation {
            weight: f64::NAN,
            ..good.clone()
        },
        Observation {
            relation: String::new(),
            ..good.clone()
        },
        Observation {
            source: Some(Origin::Item(unknown)),
            ..good.clone()
        },
        Observation {
            source: Some(Origin::Item(entity)),
            ..good.clone()
        },
        Observation {
            source: Some(Origin::Source("nowhere".into())),
            ..good.clone()
        },
    ];
    for observation in bad {
        assert!(fixture.store.observe(&[good.clone(), observation]).is_err());
    }
    assert_eq!(fixture.store.stats().unwrap().entities, 0);
    for days in [0.0, -1.0, f64::INFINITY] {
        assert!(
            fixture
                .store
                .declare_relation(&RelationSpec::event("met", days))
                .is_err()
        );
    }
    let state = RelationSpec {
        half_life_days: Some(1.0),
        ..RelationSpec::state("x")
    };
    assert_eq!(state.kind, RelationKind::State);
    assert!(fixture.store.declare_relation(&state).is_err());
    assert!(matches!(
        fixture.store.neighbors("x", &NeighborQuery::default()),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn weights_and_values_have_limits() {
    let fixture = store();
    let observe = |observation| fixture.store.observe(&[observation]);
    let fact = |value: &str| Observation::new("a", "is", Object::value(value));
    for weight in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
        assert!(matches!(
            observe(fact("x").weight(weight)),
            Err(Error::InvalidInput { field, .. }) if field == "observation.weight"
        ));
    }
    for value in ["", "  "] {
        assert!(matches!(
            observe(fact(value)),
            Err(Error::InvalidInput { field, .. }) if field == "observation.object"
        ));
    }
    for day in 1..=5 {
        observe(
            fact("x")
                .weight(Observation::MAX_WEIGHT)
                .at(common::day(day)),
        )
        .unwrap();
    }
    let edges = fixture
        .store
        .neighbors("a", &NeighborQuery::default())
        .unwrap();
    let json = serde_json::to_string(&edges).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Edge>>(&json).unwrap(), edges);
}

#[test]
fn entities_are_listed_page_by_page() {
    let fixture = store();
    for id in ["d", "b", "a", "c"] {
        fixture.store.put_entity(&Entity::new(id, id)).unwrap();
    }
    fixture.store.merge("a", "c").unwrap();
    let page = |after: Option<&str>, limit| -> Vec<String> {
        let entities = fixture.store.entities(after, limit).unwrap();
        entities.into_iter().map(|entity| entity.id).collect()
    };
    assert_eq!(page(None, 2), ["a", "b"]);
    assert_eq!(page(Some("b"), 2), ["d"]);
    assert_eq!(fixture.store.entities(None, 1).unwrap()[0].merged, ["c"]);
}

#[test]
fn entities_are_found_by_any_word_of_their_names() {
    let fixture = store();
    let put = |entity: Entity| fixture.store.put_entity(&entity).unwrap();
    put(Entity::new("1", "Port Ellery Harbour"));
    put(Entity::new("2", "Ellery Marsh").aliases(["The Port Ellery Boss"]));
    put(Entity::new("3", "Portia"));
    let find = |query: &str| -> Vec<String> {
        let entities = fixture.store.find_entities(query, 10).unwrap();
        entities.into_iter().map(|entity| entity.id).collect()
    };
    assert_eq!(find("harb"), ["1"]);
    assert_eq!(find("port ell"), ["1", "2"]);
    assert_eq!(find("port"), ["3", "1", "2"]);
    assert_eq!(find("ellery port"), Vec::<String>::new());
    // A new version of an entity takes its old words with it.
    put(Entity::new("1", "Quillhaven"));
    assert_eq!(find("harb"), Vec::<String>::new());
    fixture.store.delete_entity("2").unwrap();
    assert_eq!(find("boss"), Vec::<String>::new());
}

/// No call creates a circle, but a file can come from anywhere.
#[test]
fn a_file_with_a_circle_of_merges_is_an_error() {
    let fixture = store();
    for id in ["a", "b"] {
        fixture.store.put_entity(&Entity::new(id, id)).unwrap();
        fixture
            .store
            .observe(&[Observation::new(id, "is", Object::value("x"))])
            .unwrap();
    }
    rusqlite::Connection::open(fixture.path())
        .unwrap()
        .execute_batch(
            "UPDATE entities SET merged_into = (SELECT id FROM entities e WHERE e.key <> entities.key)",
        )
        .unwrap();
    assert!(matches!(fixture.store.entity("a"), Err(Error::Storage(_))));
    let declared = fixture.store.declare_relation(&RelationSpec::state("is"));
    assert!(matches!(declared, Err(Error::Storage(_))));
    assert!(matches!(
        fixture.store.link("a and b"),
        Err(Error::Storage(_))
    ));
}

#[test]
fn a_single_observation_can_be_deleted() {
    let fixture = store();
    let store = &fixture.store;
    store
        .declare_relation(&RelationSpec::state("lives_in"))
        .unwrap();
    let lives =
        |place: &str, at| Observation::new("Mira", "lives_in", Object::entity(place)).at(at);
    let (first, second) = (lives("Ellery", day(1)), lives("Quillhaven", day(5)));
    store.observe(&[first.clone(), second.clone()]).unwrap();
    let entry = &store.history("Mira", "lives_in").unwrap()[1];
    assert_eq!(entry.observations, std::slice::from_ref(&second));

    let deleted = store.delete_observation(&entry.observations[0]).unwrap();
    assert_eq!((deleted.observations, deleted.entities), (1, 1));
    let history = store.history("Mira", "lives_in").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].edge.valid_to, None);

    // Nothing is stored exactly like these.
    for other in [second, lives("Ellery", day(2)), first.clone().weight(2.0)] {
        let failed = store.delete_observation(&other);
        assert!(matches!(
            failed,
            Err(Error::NotFound(Missing::Observation { .. }))
        ));
    }
    let timeless = Observation { at: None, ..first };
    assert!(matches!(
        store.delete_observation(&timeless),
        Err(Error::InvalidInput { field, .. }) if field == "observation.at"
    ));
}
