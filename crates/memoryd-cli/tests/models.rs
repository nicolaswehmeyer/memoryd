//! The commands around models, as far as they need none.
#![cfg(feature = "models")]

mod common;

use std::thread;
use std::time::{Duration, Instant};

use common::Sandbox;
use common::client::Client;
use serde_json::json;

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
    assert_eq!(listed.len(), 5);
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
    let command = "memoryd models download compact";
    sandbox
        .run(&["--models", folder, "embed"])
        .fails(1, command);
    let command = "memoryd models download reranker";
    sandbox
        .run(&["--models", folder, "search", "heron", "--rerank"])
        .fails(1, command);
    assert!(!sandbox.path("models").exists());
    // Whoever begins a store hears of it once.
    sandbox.write("notes/b.md", "The kiln fires on Sundays.");
    let new = ["--models", folder, "--store", "new.db", "add", "notes"];
    let said = sandbox.run(&new).stderr;
    assert!(
        said.contains("`memoryd models download` gets a model once, 164 MB"),
        "{said}"
    );
    assert_eq!(sandbox.run(&new).stderr, "");
    let quiet = [
        "--models",
        folder,
        "--store",
        "other.db",
        "--words-only",
        "add",
        "notes",
    ];
    assert_eq!(sandbox.run(&quiet).stderr, "");
    // Without vectors a search needs no model.
    assert_eq!(
        sandbox
            .run(&["--json", "--models", folder, "search", "heron"])
            .json()
            .len(),
        1
    );
}

/// Needs a folder with the static model, named by `MEMORYD_MODELS`. Skipped without it.
#[test]
fn the_server_gives_all_new_text_its_vectors() {
    let Some(folder) = std::env::var_os("MEMORYD_MODELS") else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    if !folder.join("static/model.onnx").exists() {
        return;
    }
    let folder = folder.to_str().unwrap();
    let sandbox = sandbox();
    sandbox.text(&["--models", folder, "embed", "--model", "static"]);
    let vectors = || sandbox.json(&["stats"])[0]["vectors"].as_u64().unwrap();
    assert_eq!(vectors(), 1);
    let wait_for = |count: u64| {
        let start = Instant::now();
        while vectors() != count {
            assert!(start.elapsed() < Duration::from_secs(60));
            thread::sleep(Duration::from_millis(50));
        }
    };

    let mut client = Client::modern(&sandbox, &["--models", folder, "--model-idle", "0.01"]);
    let search = |client: &mut Client, query: &str| {
        let (_, result) = client.succeed("memory_search", json!({ "query": query }));
        result["hits"][0]["reference"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    client.succeed(
        "memory_add",
        json!({"id": "b", "text": "The barge sank in the harbour."}),
    );
    // What another process stores without the models is noticed as well.
    sandbox.write("c.md", "Rye bread needs a sourdough.");
    let elsewhere = sandbox.path("no-models");
    let stored = sandbox.run(&["--models", elsewhere.to_str().unwrap(), "add", "c.md"]);
    assert_eq!(stored.code, 0);
    wait_for(3);
    assert_eq!(search(&mut client, "a ship went down"), "doc:b#0");

    // The only document is replaced, and with it the last vector goes: the store still has a model afterwards.
    for id in ["c.md", "a.md"] {
        client.succeed("memory_forget", json!({"kind": "source", "id": id}));
    }
    client.succeed(
        "memory_add",
        json!({"id": "b", "text": "The barge was raised."}),
    );
    wait_for(1);

    // What was said last has its vector when the server has ended.
    client.succeed(
        "memory_add",
        json!({"id": "d", "text": "The crane is rusty."}),
    );
    client.close();
    assert_eq!(vectors(), 2);
}

#[test]
fn a_time_for_an_idle_model_is_checked() {
    let sandbox = sandbox();
    for wrong in ["soon", "-1", ""] {
        let idle = format!("--model-idle={wrong}");
        sandbox
            .run(&["mcp", &idle])
            .fails(2, "neither a number of minutes nor never");
    }
    for right in ["0.5", "never"] {
        assert_eq!(sandbox.run(&["mcp", "--model-idle", right]).code, 0);
    }
}

/// From the download on, every store that is written to is searched by meaning as well. Needs a folder with a multilingual
/// model, named by `MEMORYD_MODELS`. Skipped without it.
#[test]
fn a_model_that_is_there_is_used_unasked() {
    let Some(folder) = std::env::var_os("MEMORYD_MODELS") else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    if !folder.join("compact/model.onnx").exists() {
        return;
    }
    let folder = folder.to_str().unwrap();
    // The model is on this machine, and the store is from before that.
    let sandbox = sandbox();
    sandbox.write("notes/b.md", "The check-up at the dentist is on Tuesday.");
    let vectors = |store: &str| {
        let stats = sandbox.json(&["--store", store, "stats"]);
        stats[0]["vectors"].as_u64().unwrap()
    };
    let words = ["--models", folder, "--words-only", "add", "notes"];
    assert_eq!(sandbox.run(&words).stderr, "");
    assert_eq!(vectors("memory.db"), 0);
    let done = sandbox.run(&["--models", folder, "add", "notes"]);
    assert_eq!((done.code, &*done.stderr), (0, ""));
    assert_eq!(vectors("memory.db"), 2);
    let question = ["--models", folder, "search", "Wann muss ich zum Zahnarzt?"];
    let hits = sandbox.run(&[&["--json"], &question[..]].concat()).json();
    assert_eq!(hits[0]["reference"], "doc:b.md#0");

    // The server does it beside its work, for what is there already and for what comes.
    sandbox.text(&["--store", "served.db", "add", "notes"]);
    let mut client = Client::modern(&sandbox, &["--store", "served.db", "--models", folder]);
    client.succeed("memory_add", json!({"id": "c", "text": "Rye bread."}));
    client.close();
    assert_eq!(vectors("served.db"), 3);
}
