//! Everything somebody does who does not write in English, from the first command on.

mod common;

use std::process::Stdio;

use common::client::Client;
use common::{Outcome, Sandbox};
use serde_json::{Value, json};

const NOTES: [(&str, &str); 4] = [
    (
        "notizen/wohnung.md",
        "# Wohnung\n\nDer Mietvertrag läuft bis September.",
    ),
    (
        "notizen/kosten.md",
        "# Kosten\n\nDie Miete steigt im Herbst.",
    ),
    (
        "notizen/muell.md",
        "# Abfuhr\n\nDie Mülltonne kommt am Dienstag auf die Straße.",
    ),
    (
        "notizen/ausflug.md",
        "# Ausflug\n\nWir fahren mit der Fähre.",
    ),
];

fn german() -> Sandbox {
    let sandbox = Sandbox::new();
    for (name, text) in NOTES {
        sandbox.write(name, text);
    }
    sandbox.text(&["add", "notizen", "--languages", "de"]);
    sandbox
}

fn found(sandbox: &Sandbox, arguments: &[&str]) -> Vec<String> {
    let hits = sandbox.json(&[&["search"], arguments].concat());
    hits.iter()
        .map(|hit| hit["reference"].as_str().unwrap().to_owned())
        .collect()
}

fn codes(sandbox: &Sandbox, arguments: &[&str]) -> Vec<String> {
    let languages = sandbox.json(&[&["languages"], arguments].concat());
    languages
        .iter()
        .map(|language| language["code"].as_str().unwrap().to_owned())
        .collect()
}

fn run_in(sandbox: &Sandbox, languages: &str, arguments: &[&str]) -> Outcome {
    let output = sandbox
        .command(arguments)
        .env("MEMORYD_LANGUAGES", languages)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn a_german_memory_on_the_command_line() {
    let sandbox = german();
    assert_eq!(sandbox.text(&["languages", "show"]), "de  German\n");
    assert!(sandbox.text(&["stats"]).contains("german"));
    // A word finds the compound it is a part of, and in all its forms.
    let contract = "doc:wohnung.md#0";
    for word in ["Vertrag", "Verträge", "Mietverträge"] {
        assert_eq!(found(&sandbox, &[word]), [contract], "{word}");
    }
    assert_eq!(found(&sandbox, &["Fähren"]), ["doc:ausflug.md#0"]);

    // While somebody types, also without an umlaut on the keyboard.
    sandbox.text(&["typeahead", "on"]);
    for typed in ["müll", "muell", "mull"] {
        let hits = found(&sandbox, &[typed, "--mode", "typeahead"]);
        assert_eq!(hits, ["doc:muell.md#0"], "{typed}");
    }

    // Words that no text has.
    assert!(found(&sandbox, &["Kündigung"]).is_empty());
    let hint = json!({"target": {"source": "wohnung.md"}, "text": "Kündigung, Auszug"});
    let written = sandbox.run_with(&["hints", "put", "-"], &hint.to_string());
    assert_eq!(written.code, 0, "{}", written.stderr);
    assert_eq!(found(&sandbox, &["Kündigungen"]), [contract]);
    assert_eq!(
        sandbox.text(&["hints", "show", "wohnung.md"]),
        "Kündigung, Auszug\n"
    );

    // Everything goes along, whatever the environment says about new stores.
    sandbox.text(&["export", "alles.jsonl"]);
    let copied = run_in(
        &sandbox,
        "en",
        &["--store", "kopie.db", "import", "alles.jsonl"],
    );
    assert_eq!(copied.code, 0, "{}", copied.stderr);
    for word in ["Vertrag", "Kündigung"] {
        assert_eq!(found(&sandbox, &[word, "--store", "kopie.db"]), [contract]);
    }
    let typed = ["muell", "--mode", "typeahead", "--store", "kopie.db"];
    assert_eq!(found(&sandbox, &typed), ["doc:muell.md#0"]);
    sandbox.text(&["backup", "sicherung.db"]);
    assert_eq!(
        codes(&sandbox, &["show", "--store", "sicherung.db"]),
        ["de"]
    );
}

#[test]
fn a_german_memory_through_the_server() {
    let sandbox = Sandbox::new();
    let mut client = Client::modern(&sandbox, &["--languages", "de"]);
    for (id, text) in NOTES {
        client.succeed("memory_add", json!({"id": id, "text": text}));
    }
    let turns = json!([
        {"role": "user", "text": "Die Haustür klemmt.", "author": "Jörg Müller", "key": "m1", "metadata": {"kanal": "sms"}},
        {"role": "user", "text": "Der Schlüsseldienst kommt morgen.", "key": "m2"}
    ]);
    let chat = json!({"id": "chat", "turns": turns, "metadata": {"ort": "Haus"}});
    client.succeed("memory_add", chat);
    let mut found = |query: Value| -> Vec<Value> {
        let (_, result) = client.succeed("memory_search", query);
        result["hits"].as_array().unwrap().clone()
    };
    for (word, reference) in [
        ("Vertrag", "doc:notizen/wohnung.md#0"),
        ("Verträge", "doc:notizen/wohnung.md#0"),
        ("Muelltonne", "doc:notizen/muell.md#0"),
        ("Fähren", "doc:notizen/ausflug.md#0"),
    ] {
        assert_eq!(
            found(json!({"query": word}))[0]["reference"],
            reference,
            "{word}"
        );
    }
    let filter = json!({"query": "Haustür", "metadata": {"kanal": "sms"}, "with_metadata": true});
    let hit = &found(filter)[0];
    assert_eq!(
        (&hit["key"], &hit["source_metadata"]["ort"]),
        (&json!("m1"), &json!("Haus"))
    );

    // Words for what is stored already, for a source and for a single turn.
    for (id, hints) in [
        ("notizen/wohnung.md", "Kündigung"),
        ("turn:chat#1", "Aussperrung"),
    ] {
        let (text, _) = client.succeed("memory_add", json!({"id": id, "hints": hints}));
        assert_eq!(text, "1 hint new or changed\n");
        let (_, result) = client.succeed("memory_search", json!({"query": hints}));
        let hits = result["hits"].as_array().unwrap();
        assert!(
            hits[0]["reference"]
                .as_str()
                .unwrap()
                .contains(id.trim_start_matches("turn:"))
        );
    }
    // The log was shortened elsewhere.
    let shorter = json!({"id": "chat", "replace": true, "turns": [
        {"role": "user", "text": "Der Schlüsseldienst kommt heute.", "key": "m2"}
    ]});
    client.succeed("memory_add", shorter);
    client.close();
    assert_eq!(codes(&sandbox, &["show"]), ["de"]);
    let turns = sandbox.json(&["show", "chat"]);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0], sandbox.json(&["show", "chat", "--key", "m2"])[0]);
    sandbox
        .run(&["show", "chat", "--key", "m1"])
        .fails(1, "a turn with the key");
}

#[test]
fn every_command_that_creates_a_store_takes_its_languages() {
    let commands: [(&[&str], &str); 5] = [
        (&["add", "a.md"], ""),
        (
            &["import-chat", "-"],
            r#"{"conversation": "c", "role": "user", "text": "Hallo"}"#,
        ),
        (
            &["observe"],
            r#"{"subject": "a", "relation": "b", "object": {"value": "c"}}"#,
        ),
        (&["relation", "declare", "wohnt_in", "state"], ""),
        (&["entity", "put", "mira", "--name", "Mira"], ""),
    ];
    for (arguments, input) in commands {
        let sandbox = Sandbox::new();
        sandbox.write("a.md", "Hallo");
        let arguments = [arguments, &["--languages", "German,sv"]].concat();
        let done = sandbox.run_with(&arguments, input);
        assert_eq!((done.code, &*done.stderr), (0, ""), "{arguments:?}");
        assert_eq!(codes(&sandbox, &["show"]), ["de", "sv"], "{arguments:?}");
    }
}

#[test]
fn a_store_keeps_its_languages_until_they_are_set() {
    let sandbox = Sandbox::new();
    sandbox.write("a.md", "Der Mietvertrag der Miete.");
    sandbox.text(&["add", "a.md"]);
    assert_eq!(codes(&sandbox, &["show"]), ["en"]);
    // Asked for in the command itself it is an error, and nothing is stored.
    sandbox.write("b.md", "Mehr.");
    sandbox
        .run(&["add", "b.md", "--languages", "de"])
        .fails(1, "`memoryd languages set de` changes it");
    assert_eq!(sandbox.json(&["sources"]).len(), 1);
    // A variable is for new stores, so it only says so.
    let noted = run_in(&sandbox, "de", &["add", "b.md"]);
    assert_eq!(noted.code, 0);
    assert!(
        noted
            .stderr
            .contains("MEMORYD_LANGUAGES: the store has the language English")
    );
    assert_eq!(codes(&sandbox, &["show"]), ["en"]);
    // The same ones in another order are the same.
    assert!(found(&sandbox, &["Vertrag"]).is_empty());
    assert_eq!(
        sandbox.text(&["languages", "set", "en", "de"]),
        "en  English\nde  German\n"
    );
    assert_eq!(found(&sandbox, &["Vertrag"]), ["doc:a.md#0"]);
    sandbox.text(&["add", "b.md", "--languages", "de,en"]);
    // The server is not stopped by the variable either.
    let served = run_in(&sandbox, "fr", &["mcp"]);
    assert_eq!(served.code, 0, "{}", served.stderr);
    assert!(served.stderr.contains("memoryd languages set fr"));
    assert_eq!(sandbox.text(&["languages", "set", "none"]), "none\n");
    assert!(found(&sandbox, &["Verträge"]).is_empty());

    let new = run_in(&sandbox, "de en", &["--store", "neu.db", "add", "a.md"]);
    assert_eq!((new.code, &*new.stderr), (0, ""));
    assert_eq!(
        codes(&sandbox, &["show", "--store", "neu.db"]),
        ["de", "en"]
    );
}

#[test]
fn unknown_languages_are_named() {
    let sandbox = Sandbox::new();
    sandbox.write("a.md", "Hallo");
    sandbox
        .run(&["add", "a.md", "--languages", "xx"])
        .fails(2, "there is no language \"xx\"");
    run_in(&sandbox, "xx", &["add", "a.md"]).fails(2, "MEMORYD_LANGUAGES: there is no language");
    assert!(!sandbox.path("memory.db").exists());
    let all = codes(&sandbox, &["list"]);
    assert_eq!(all.len(), 10);
    for code in all {
        let store = format!("{code}.db");
        sandbox.text(&["--store", &store, "add", "a.md", "--languages", &code]);
        assert_eq!(codes(&sandbox, &["show", "--store", &store]), [code]);
    }
}

#[test]
fn an_upgrade_can_be_refused() {
    let sandbox = Sandbox::new();
    let old = common::fixtures().join("stores/0.1.0.store");
    std::fs::copy(&old, sandbox.path("memory.db")).unwrap();
    for command in [&["stats"][..], &["search", "heron"], &["mcp"]] {
        sandbox
            .run(&[&["--no-upgrade"], command].concat())
            .fails(1, "has to be upgraded first");
    }
    let unchanged = std::fs::read(sandbox.path("memory.db")).unwrap();
    assert_eq!(unchanged, std::fs::read(old).unwrap());
    sandbox.text(&["stats"]);
    sandbox.text(&["--no-upgrade", "stats"]);
}

#[test]
fn metadata_goes_in_and_comes_back() {
    let sandbox = Sandbox::new();
    sandbox.write("a.md", "Der Kessel ist undicht.");
    let add = [
        "add",
        "a.md",
        "--metadata",
        "stufe=3",
        "--metadata",
        "ort=Keller",
    ];
    sandbox.text(&[&add[..], &["--languages", "de"]].concat());
    let line = r#"{"conversation": "c", "role": "user", "text": "Der Kessel pfeift.", "conversation_metadata": {"kanal": "sms"}}"#;
    assert_eq!(sandbox.run_with(&["import-chat", "-"], line).code, 0);
    let hits = sandbox.json(&[
        "search",
        "Kessel",
        "--with-metadata",
        "--metadata",
        "stufe=3",
    ]);
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0]["source_metadata"],
        json!({"stufe": 3, "ort": "Keller"})
    );
    let hits = sandbox.json(&[
        "search",
        "Kessel",
        "--with-metadata",
        "--metadata",
        "kanal=sms",
    ]);
    assert_eq!(hits[0]["source_metadata"]["kanal"], "sms");
}
