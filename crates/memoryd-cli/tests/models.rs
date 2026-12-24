//! The commands around models, as far as they need none.
#![cfg(feature = "models")]

mod common;

use common::Sandbox;

fn sandbox() -> Sandbox {
    let sandbox = Sandbox::new();
    sandbox.write("notes/a.md", "The heron nests in March.");
    sandbox.text(&["add", "notes"]);
    sandbox
}

#[test]
fn models_are_listed_with_their_licence() {
    let sandbox = sandbox();
    let folder = sandbox.path("models");
    let folder = folder.to_str().unwrap();
    let listed = sandbox
        .run(&["--json", "--models", folder, "models", "list"])
        .json();
    assert_eq!(listed.len(), 3);
    for model in listed {
        assert_eq!(model["downloaded"], false);
        assert!(model["folder"].as_str().unwrap().starts_with(folder));
        let origin = model["origin"].as_str().unwrap();
        assert!(origin.ends_with("MIT") || origin.ends_with("Apache-2.0"));
    }
}

#[test]
fn a_missing_model_is_named_and_not_downloaded() {
    let sandbox = sandbox();
    let folder = sandbox.path("models");
    let folder = folder.to_str().unwrap();
    let command = "memoryd models download english";
    sandbox
        .run(&["--models", folder, "embed"])
        .fails(1, command);
    let command = "memoryd models download reranker";
    sandbox
        .run(&["--models", folder, "search", "heron", "--rerank"])
        .fails(1, command);
    assert!(!sandbox.path("models").exists());
    // Without vectors a search needs no model.
    assert_eq!(
        sandbox
            .run(&["--json", "--models", folder, "search", "heron"])
            .json()
            .len(),
        1
    );
}
