//! Hits as text for a prompt.

mod common;

use common::{day, document, paragraph, store, turn};
use memoryd::{Conversation, Entity, Object, Observation, Query, Rendering};
use proptest::prelude::*;

#[test]
fn hits_stand_below_what_they_come_from_in_the_order_of_time() {
    let fixture = store();
    let s = &fixture.store;
    let late = [
        turn("user", day(9), "The regatta was moved.").author("Mira"),
        turn("assistant", day(9), "Noted."),
        turn("user", day(9), "Lunch?").author("Mira"),
        turn("user", day(9), "Is the regatta in two weeks or next month?").author("Bram"),
    ];
    s.put_turns(Conversation::new("late").title("Plans"), &late)
        .unwrap();
    let early = [turn("user", day(5), "I signed up for the regatta yesterday.").author("Bram")];
    s.put_turns("early", &early).unwrap();
    let text = "# Regatta\n\n## Rules\n\nThe regatta starts at nine, as decided last week.";
    s.put_document(&document("rules", "Regatta", text)).unwrap();
    s.put_entity(&Entity::new("regatta", "regatta")).unwrap();
    let fact = Observation::new("regatta", "starts", Object::value("nine")).at(day(3));
    s.observe(&[fact]).unwrap();

    let context = s.context("When is the regatta?").unwrap();
    assert_eq!(
        context.text,
        "## Regatta, as of Thursday, 2026-01-01\n\
         # Regatta\n\n## Rules\n\nThe regatta starts at nine, as decided last week.\n\n\
         ## Facts about regatta\n\
         regatta starts nine (2026-01-03)\n\n\
         ## Conversation, Monday, 2026-01-05\n\
         Bram: I signed up for the regatta yesterday [2026-01-04].\n\n\
         ## Plans, Friday, 2026-01-09\n\
         Mira: The regatta was moved.\n\
         assistant: Noted.\n\
         Mira: Lunch?\n\
         Bram: Is the regatta in two weeks or next month [2026-02]?"
    );
    assert_eq!(context.hits.len(), 7);
    // The hits have the text as it was stored.
    assert!(context.hits.iter().all(|hit| !hit.text.contains('[')));

    let hits = s.search("moved").unwrap();
    let rendering = Rendering {
        references: true,
        ..Rendering::default()
    };
    let first = s.render(hits[..1].to_vec(), &rendering).unwrap();
    assert_eq!(
        first.text,
        "## Plans, Friday, 2026-01-09\nMira (turn:late#0): The regatta was moved."
    );
    assert_eq!(s.render(Vec::new(), &rendering).unwrap().text, "");
}

#[test]
fn a_gap_between_turns_is_shown() {
    let fixture = store();
    let turns = ["The heron nests.", "Yes.", "Really?", "The heron left."];
    let turns = turns.map(|text| turn("user", day(1), text));
    fixture.store.put_turns("chat", &turns).unwrap();
    let query = Query::new("heron").min_evidence(0.5);
    let context = fixture.store.context(query).unwrap();
    assert_eq!(
        context.text,
        "## Conversation, Thursday, 2026-01-01\nuser: The heron nests.\n…\nuser: The heron left."
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn the_budget_holds_with_everything_that_is_added(budget in 0_usize..2500, turns in 1_usize..12) {
        let fixture = store();
        for n in 0..turns {
            let text = format!("The heron came last week, and yesterday too. {}", paragraph("herons", 40 * n));
            let turns = [turn("user", day(1 + n as u32), &text).author("Mira")];
            fixture.store.put_turns(format!("chat-{n}"), &turns).unwrap();
        }
        let context = fixture.store.context(Query::new("heron").budget(budget)).unwrap();
        prop_assert!(context.text.chars().count() <= budget);
        prop_assert_eq!(context.text.is_empty(), context.hits.is_empty());
        let whole = fixture.store.context(Query::new("heron").no_budget()).unwrap();
        prop_assert!(whole.hits.iter().all(|hit| !hit.truncated));
    }
}
