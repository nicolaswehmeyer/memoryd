mod common;

use common::{Fixture, store};
use memoryd::{Document, Entity, Item, Mode, Query, Turn};
use proptest::prelude::*;

fn holding(texts: &[&str]) -> Fixture {
    let fixture = store();
    for (n, text) in texts.iter().enumerate() {
        fixture
            .store
            .put_document(&Document::new(format!("d{n}"), *text))
            .unwrap();
    }
    fixture
}

#[test]
fn chinese_and_japanese_are_found_inside_a_sentence() {
    let fixture = holding(&[
        "昨日東京都の会議で新しい予算を決めました。",
        "我们决定下周发布新版本。",
        "Das Treffen in Kyoto fand nicht statt.",
    ]);
    assert_eq!(fixture.references("東京"), ["doc:d0#0"]);
    assert_eq!(fixture.references("東京都の予算"), ["doc:d0#0"]);
    assert_eq!(fixture.references("会"), ["doc:d0#0"]);
    assert_eq!(fixture.references("发布"), ["doc:d1#0"]);
    assert!(fixture.search("京東").is_empty());
}

#[test]
fn accents_and_combining_marks_do_not_matter() {
    let fixture = holding(&["Le cafe\u{301} ferme à midi.", "Привет, Юрий!", "Ελλάδα"]);
    assert_eq!(fixture.references("CAFÉ"), ["doc:d0#0"]);
    assert_eq!(fixture.references("cafe"), ["doc:d0#0"]);
    assert_eq!(fixture.references("юрий"), ["doc:d1#0"]);
    assert_eq!(fixture.references("ΕΛΛΆΔΑ"), ["doc:d2#0"]);
}

#[test]
fn scripts_with_vowel_signs_are_found() {
    let fixture = holding(&["यह एक हिन्दी वाक्य है।", "ภาษาไทย ง่ายมาก", "한국어 문장입니다"]);
    assert_eq!(fixture.references("हिन्दी"), ["doc:d0#0"]);
    assert_eq!(fixture.references("ภาษาไทย"), ["doc:d1#0"]);
    assert_eq!(fixture.references("한국어"), ["doc:d2#0"]);
}

#[test]
fn emoji_are_kept_but_not_searched() {
    let fixture = holding(&["Ship it 🚀👩‍👩‍👧", "🎉"]);
    assert!(fixture.search("🚀").is_empty());
    assert_eq!(fixture.search("ship")[0].text, "Ship it 🚀👩‍👩‍👧");
}

#[test]
fn very_long_words_are_stored_and_found_by_their_start() {
    let long = "a1".repeat(100_000);
    let fixture = holding(&[&format!("before {long} after")]);
    assert!(fixture.rows().0 > 100);
    assert_eq!(fixture.search(&long).len(), 1);
    assert_eq!(fixture.search("before").len(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_text_can_be_stored_and_searched(
        text in any::<String>(),
        unicode in "(\\PC|\\s){0,80}",
        name in "\\PC{1,20}",
        budget in 0usize..200,
    ) {
        let fixture = store();
        let store = &fixture.store;
        let stored = store.put_document(&Document::new("d", text.clone())).unwrap();
        let mut whole = String::new();
        for reference in &stored.references {
            let Item::Document(item) = store.open_item(reference).unwrap() else {
                panic!("not a document");
            };
            whole.push_str(&item.passage.text);
        }
        prop_assert_eq!(&whole, &text);
        store.put_turns("t", &[Turn::new("user", unicode.clone())]).unwrap();
        if !name.trim().is_empty() {
            store.put_entity(&Entity::new("e", name.clone())).unwrap();
        }
        for query in [&text, &unicode, &name] {
            store.link(query).unwrap();
            store.find_entities(query, 5).unwrap();
            for mode in [Mode::Ask, Mode::Inject] {
                let query = Query {
                    min_evidence: Some(0.0),
                    recent: 2,
                    ..Query::new(query.as_str()).mode(mode).budget(budget)
                };
                let hits = store.search(&query).unwrap();
                let used: usize = hits.iter().map(|hit| hit.text.chars().count()).sum();
                prop_assert!(used <= budget);
            }
        }
        store.delete_source("d").unwrap();
        store.delete_source("t").unwrap();
        prop_assert_eq!(fixture.rows(), (0, 0, 0));
    }
}
