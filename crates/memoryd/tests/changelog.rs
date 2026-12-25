//! The code in the changelog, which has to compile and to be what stands there.

use std::fs;
use std::time::Duration;

use memoryd::{ColumnWeights, Options, Query, Turn};

#[test]
fn the_advice_for_new_fields_compiles() {
    let turn = Turn {
        author: Some("Mira".to_owned()),
        ..Turn::new("user", "The ferry leaves at nine.")
    };
    let query = Query {
        limit: Some(5),
        ..Query::default()
    };
    let options = Options {
        busy_timeout: Duration::from_secs(1),
        ..Options::default()
    };
    let weights = ColumnWeights {
        title: 3.0,
        ..ColumnWeights::default()
    };
    // What was not named has its default.
    assert_eq!((turn.key, query.metadata), (None, false));
    assert_eq!((options.upgrade, weights.hints), (true, 1.0));

    let source = include_str!("changelog.rs");
    let changelog = concat!(env!("CARGO_MANIFEST_DIR"), "/../../CHANGELOG.md");
    let changelog = fs::read_to_string(changelog).unwrap().replace('\r', "");
    let blocks: Vec<&str> = changelog.split("```rust\n").skip(1).collect();
    assert_eq!(blocks.len(), 1);
    for line in blocks[0].split("```").next().unwrap().lines() {
        assert!(source.contains(line), "{line}");
    }
}
