//! Every command, as a user or a script runs it.

mod common;

use std::process::Stdio;

use common::{Outcome, Sandbox, fields, fixtures};
use memoryd::Query;
use serde_json::{Value, json};

const CHAT: &str = r#"{"conversation":"standup","role":"user","author":"Mira","time":"2026-03-02T09:00:00Z","text":"The invoice export is slow again.","title":"Standup","collection":"work"}
{"conversation":"leak","role":"user","time":"2026-04-14T19:02:00Z","text":"Water drips under the kitchen sink."}

{"conversation":"standup","role":"assistant","time":"2026-03-02T09:01:00Z","text":"The nightly backup runs at the same time."}
"#;

fn import_chat(sandbox: &Sandbox) -> Outcome {
    sandbox.run_with(&["--json", "import-chat", "-"], CHAT)
}

/// Mira moved once; both facts come from the standup.
fn observe_moves(sandbox: &Sandbox) {
    import_chat(sandbox).json();
    sandbox.text(&["relation", "declare", "lives_in", "state"]);
    let facts = r#"{"subject":"Mira","relation":"lives_in","object":{"value":"Port Ellery"},"at":"2024-05-01T00:00:00Z","source":{"source":"standup"}}
{"subject":"Mira","relation":"lives_in","object":{"value":"Quillhaven"},"at":"2026-02-01T00:00:00Z","source":{"item":"turn:standup#0"}}"#;
    let observed = sandbox.run_with(&["--json", "observe"], facts).json();
    assert_eq!(
        observed,
        [json!({"added": 2, "unchanged": 0, "entities_created": ["Mira"], "redacted": 0})]
    );
}

fn references(hits: &[Value]) -> Vec<&str> {
    hits.iter()
        .map(|hit| hit["reference"].as_str().unwrap())
        .collect()
}

#[test]
fn adding_a_directory_twice_changes_nothing() {
    let sandbox = Sandbox::new();
    let notes = fixtures().join("notes");
    let add = ["add", notes.to_str().unwrap(), "--collection", "notes"];
    let first = sandbox.json(&add);
    assert_eq!(first.len(), 40);
    assert!(first.iter().all(|stored| stored["created"] == true));
    assert_eq!(first[0]["source"], "home/allotment.md");
    assert_eq!(
        fields(&first[0]),
        [
            "added",
            "changed",
            "created",
            "metadata_changed",
            "observations_removed",
            "redacted",
            "references",
            "removed",
            "source",
            "unchanged"
        ]
    );

    let second = sandbox.text(&add);
    assert_eq!(second.lines().count(), 40);
    assert!(second.lines().all(|line| line.starts_with("unchanged  ")));

    let source = &sandbox.json(&["sources", "--collection", "notes", "--limit", "1"])[0];
    assert_eq!(source["collection"], "notes");
    assert!(source["title"].is_string());
}

#[test]
fn only_visible_text_files_of_a_directory_are_added() {
    let sandbox = Sandbox::new();
    for name in [
        "d/a.md",
        "d/b.TXT",
        "d/c/d.markdown",
        "d/e.rs",
        "d/.git/f.md",
        "d/.g.md",
    ] {
        sandbox.write(name, "# Title\n\nText.");
    }
    let ids = |stored: Vec<Value>| -> Vec<String> {
        stored
            .iter()
            .map(|stored| stored["source"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        ids(sandbox.json(&["add", "d"])),
        ["a.md", "b.TXT", "c/d.markdown"]
    );
    assert_eq!(
        ids(sandbox.json(&["add", "--root", ".", "d/c", "d/e.rs"])),
        ["d/c/d.markdown", "d/e.rs"]
    );
    assert_eq!(
        ids(sandbox.json(&["add", "d/c/d.markdown"])),
        ["d.markdown"]
    );
}

#[test]
fn a_changed_file_is_updated() {
    let sandbox = Sandbox::new();
    sandbox.write("note.md", "# Bread\n\nRye flour.");
    assert_eq!(
        sandbox.text(&["add", "note.md"]),
        "added      note.md  1 passage\n"
    );
    sandbox.write("note.md", "# Bread\n\nSpelt flour.");
    assert_eq!(
        sandbox.text(&["add", "note.md"]),
        "updated    note.md  1 passage new, 1 removed, new title, collection or time\n"
    );
    let source = &sandbox.json(&["sources"])[0];
    assert_eq!(source["title"], "Bread");
    assert_eq!(
        sandbox.text(&["add", "note.md", "--collection", "home"]),
        "updated    note.md  1 passage, new title, collection or time\n"
    );
}

#[test]
fn add_refuses_what_would_get_lost() {
    let sandbox = Sandbox::new();
    sandbox.write("a/note.md", "One.");
    sandbox.write("b/note.md", "Two.");
    std::fs::create_dir(sandbox.path("empty")).unwrap();
    sandbox.run(&["add", "a", "b"]).fails(1, "--root");
    sandbox
        .run(&["add", "empty"])
        .fails(1, "no .md, .markdown or .txt files");
    sandbox.run(&["add", "missing.md"]).fails(1, "missing.md");
    sandbox
        .run(&["add", "--root", "a", "b"])
        .fails(1, "is not inside");
    assert!(!sandbox.path("memory.db").exists());
}

#[test]
fn front_matter_with_any_line_ending_is_not_a_title() {
    let sandbox = Sandbox::new();
    let text = "---\n# comment\ntags: a\n---\n# Bread\n\nFlour.\n";
    sandbox.write("d/lf.md", text);
    sandbox.write("d/crlf.md", &text.replace('\n', "\r\n"));
    sandbox.text(&["add", "d"]);
    for source in sandbox.json(&["sources"]) {
        assert_eq!(source["title"], "Bread", "{source}");
    }
}

#[test]
fn an_unreadable_file_does_not_stop_the_others() {
    let sandbox = Sandbox::new();
    sandbox.write("d/good.md", "Text.");
    std::fs::write(sandbox.path("d/bad.md"), [0xff, 0xfe]).unwrap();
    let outcome = sandbox.run(&["add", "d"]);
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stdout, "added      good.md  1 passage\n");
    assert!(outcome.stderr.contains("bad.md"));
    assert!(outcome.stderr.contains("1 of 2 files"));
}

#[test]
fn closing_the_output_does_not_stop_a_write() {
    let sandbox = Sandbox::new();
    let mut child = sandbox
        .command(&["add"])
        .arg(fixtures().join("notes"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(sandbox.json(&["stats"])[0]["documents"], 40);
}

#[test]
fn a_refused_file_does_not_stop_the_others() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    sandbox.write("d/leak.md", "Text.");
    sandbox.write("d/other.md", "Text.");
    std::fs::rename(sandbox.path("d/leak.md"), sandbox.path("d/leak")).unwrap();
    let outcome = sandbox.run(&["add", "d", "d/leak"]);
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stdout, "added      other.md  1 passage\n");
    assert!(outcome.stderr.contains("source \"leak\" is a conversation"));
    assert!(outcome.stderr.contains("1 of 2 files"));
}

#[test]
fn a_growing_chat_log_can_be_imported_again() {
    let sandbox = Sandbox::new();
    let stored = import_chat(&sandbox).json();
    assert_eq!(
        stored[0]["references"],
        json!(["turn:standup#0", "turn:standup#1"])
    );
    assert_eq!(stored[1]["source"], "leak");

    sandbox.write("chat.jsonl", CHAT);
    let again = sandbox.json(&["import-chat", "chat.jsonl"]);
    assert_eq!(
        (&again[0]["added"], &again[0]["unchanged"]),
        (&json!(0), &json!(2))
    );

    let sources = sandbox.json(&["sources"]);
    assert_eq!(sources[1]["title"], "Standup");
    assert_eq!(sources[1]["collection"], "work");
}

#[test]
fn a_malformed_line_stores_nothing() {
    let sandbox = Sandbox::new();
    let line = r#"{"conversation":"a","role":"user","text":"b"}"#;
    for (bad, reason) in [
        ("not json", "stdin, line 2: not a JSON object"),
        ("[1, 2]", "stdin, line 2: not a JSON object"),
        ("{", "stdin, line 2: not valid JSON: EOF while parsing"),
        (
            "{'a'}",
            "stdin, line 2: not valid JSON: key must be a string at column 2",
        ),
        (
            r#"{"conversation":"a","role":"user"}"#,
            "missing field `text`",
        ),
        (
            r#"{"conversation":"a","role":"user","text":"b","txet":""}"#,
            "unknown field `txet`",
        ),
    ] {
        sandbox
            .run_with(&["import-chat", "-"], &format!("{line}\n{bad}\n"))
            .fails(1, reason);
    }
    sandbox
        .run_with(&["observe"], r#"{"subject":"Mira"}"#)
        .fails(1, "stdin, line 1: missing field `relation`");
    assert!(!sandbox.path("memory.db").exists());
}

#[test]
fn search_applies_its_filters() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    sandbox.write(
        "export.md",
        "# Invoice export\n\nThe export of invoices needs an index.",
    );
    sandbox.text(&["add", "export.md", "--collection", "docs"]);

    let search =
        |arguments: &[&str]| sandbox.json(&[&["search", "invoice export"], arguments].concat());
    let all = search(&[]);
    // The two with the words, and the answer beside one of them.
    assert_eq!(all.len(), 3);
    assert_eq!(
        fields(&all[0]),
        [
            "author",
            "channels",
            "collection",
            "heading",
            "kind",
            "merged",
            "reference",
            "role",
            "scores",
            "source",
            "text",
            "time",
            "title",
            "truncated"
        ]
    );
    let document = ["doc:export.md#0"];
    let turn = ["turn:standup#0", "turn:standup#1"];
    assert_eq!(references(&search(&["--kind", "document"])), document);
    assert_eq!(references(&search(&["--kind", "turn"])), turn);
    assert_eq!(references(&search(&["--collection", "work"])), turn);
    assert_eq!(references(&search(&["--before", "2026-03-03"])), turn);
    assert_eq!(
        references(&search(&["--after", "2026-03-02T09:00:01Z"])),
        document
    );
    assert_eq!(search(&["--limit", "1"]).len(), 1);
    assert_eq!(search(&["--kind", "document", "--kind", "turn"]).len(), 3);
    let characters: usize = search(&["--budget", "40"])
        .iter()
        .map(|hit| hit["text"].as_str().unwrap().chars().count())
        .sum();
    assert!((1..=40).contains(&characters));

    // One word of three is enough to ask and not to inject.
    let third = |arguments: &[&str]| {
        !sandbox
            .json(&[&["search", "invoice sandcastle opera"], arguments].concat())
            .is_empty()
    };
    assert!(third(&["--mode", "ask"]));
    assert!(!third(&["--mode", "inject"]));
    assert!(!third(&["--min-evidence", "0.9"]));
    assert!(third(&["--mode", "inject", "--min-evidence", "0.1"]));
}

#[test]
fn a_source_gives_a_limited_number_of_hits() {
    let sandbox = Sandbox::new();
    let turns: String = (0..Query::DEFAULT_PER_SOURCE + 1)
        .map(|n| {
            format!("{{\"conversation\":\"a\",\"role\":\"user\",\"text\":\"Heron nest {n}\"}}\n")
        })
        .collect();
    sandbox
        .run_with(&["--json", "import-chat", "-"], &turns)
        .json();
    assert_eq!(
        sandbox.json(&["search", "heron nest"]).len(),
        Query::DEFAULT_PER_SOURCE
    );
    assert_eq!(
        sandbox
            .json(&["search", "heron nest", "--per-source", "3"])
            .len(),
        3
    );
}

#[test]
fn a_search_without_hits_prints_nothing() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    for arguments in [&["search", "zebra"][..], &["--json", "search", "zebra"]] {
        let outcome = sandbox.run(arguments);
        assert_eq!((outcome.code, outcome.stdout.as_str()), (0, ""));
        assert_eq!(outcome.stderr, "");
    }
    let recent = sandbox.json(&["search", "zebra", "--recent", "1"]);
    assert_eq!(references(&recent), ["turn:leak#0"]);
}

#[test]
fn a_printed_reference_opens() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    let text = sandbox.text(&["search", "nightly backup"]);
    let reference = text.split_whitespace().next().unwrap();
    assert_eq!(reference, "turn:standup#1");

    let item = &sandbox.json(&["open", reference])[0];
    assert_eq!(item["kind"], "turn");
    assert_eq!(item["turn"]["role"], "assistant");
    assert_eq!(item["before"]["author"], "Mira");
    assert_eq!(item["after"], Value::Null);
    let text = sandbox.text(&["open", reference]);
    assert!(text.contains("\n> turn:standup#1  assistant  2026-03-02 09:01\n  The nightly"));

    let item = &sandbox.json(&["open", "entity:Mira"])[0];
    assert_eq!(item["entity"]["name"], "Mira");
    assert_eq!(item["edges"][0]["object"], json!({"value": "Quillhaven"}));
}

#[test]
fn one_fact_comes_from_flags() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    let observe = [
        "observe",
        "--subject",
        "Mira",
        "--relation",
        "works_on",
        "--entity",
        "Heron",
        "--at",
        "2026-03-02",
        "--weight",
        "2",
        "--source",
        "turn:standup#0",
    ];
    assert_eq!(
        sandbox.text(&observe),
        "1 fact stored\nnew entities: Mira, Heron\n"
    );
    assert_eq!(sandbox.text(&observe), "0 facts stored, 1 already known\n");
    let history = sandbox.json(&["entity", "history", "Mira", "works_on"]);
    assert_eq!(
        history[0]["observations"],
        json!([{
            "subject": "Mira",
            "relation": "works_on",
            "object": {"entity": "Heron"},
            "at": "2026-03-02T00:00:00.000Z",
            "weight": 2.0,
            "source": {"item": "turn:standup#0"}
        }])
    );
}

#[test]
fn an_entity_gets_a_name_and_aliases() {
    let sandbox = Sandbox::new();
    let put = [
        "entity",
        "put",
        "person:mira",
        "--name",
        "Mira",
        "--kind",
        "person",
        "--alias",
        "Mira Tolland",
        "--alias",
        "MT",
        "--attrs",
        r#"{"desk": 4}"#,
    ];
    let mira = json!({
        "id": "person:mira", "kind": "person", "name": "Mira", "aliases": ["Mira Tolland", "MT"],
        "attrs": {"desk": 4}, "merged": []
    });
    assert_eq!(sandbox.json(&put), std::slice::from_ref(&mira));
    assert_eq!(
        sandbox.json(&["link", "Ask Mira."])[0]["entity"],
        "person:mira"
    );
    sandbox.text(&["entity", "put", "project:heron", "--name", "Heron"]);
    let ids = |arguments: &[&str]| -> Vec<Value> {
        let entities = sandbox.json(&[&["entity", "list"], arguments].concat());
        entities.iter().map(|entity| entity["id"].clone()).collect()
    };
    assert_eq!(ids(&[]), ["person:mira", "project:heron"]);
    assert_eq!(ids(&["--limit", "1"]), ["person:mira"]);
    assert_eq!(ids(&["--after", "person:mira"]), ["project:heron"]);

    let replaced = sandbox.json(&["entity", "put", "person:mira", "--name", "Mira T."]);
    assert_eq!(
        (&replaced[0]["aliases"], &replaced[0]["attrs"]),
        (&json!([]), &json!(null))
    );
    sandbox
        .run(&["entity", "put", "a"])
        .fails(2, "--name <NAME>");
    sandbox
        .run(&["entity", "put", "a", "--name", "A", "--attrs", "{"])
        .fails(2, "--attrs <JSON>");
}

#[test]
fn a_whole_source_is_shown() {
    let sandbox = Sandbox::new();
    let text = "# Bread\n\nRye flour.\n\n## Oven\n\nHot.\n";
    sandbox.write("bread.md", text);
    sandbox.text(&["add", "bread.md"]);
    import_chat(&sandbox).json();
    assert_eq!(sandbox.text(&["show", "bread.md"]), text);
    let document = &sandbox.json(&["show", "bread.md"])[0];
    assert_eq!(
        (&document["text"], &document["title"]),
        (&json!(text), &json!("Bread"))
    );

    let turns = sandbox.json(&["show", "standup"]);
    assert_eq!(references(&turns), ["turn:standup#0", "turn:standup#1"]);
    assert_eq!(turns[0]["author"], "Mira");
    assert!(
        sandbox
            .text(&["show", "standup"])
            .starts_with("conversation standup  Standup")
    );
    sandbox
        .run(&["show", "nothing"])
        .fails(1, "`memoryd sources` lists the ids");
}

#[test]
fn a_backup_is_a_store() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    let copied = sandbox.json(&["backup", "copy.db"]);
    assert_eq!(
        (&copied[0]["turns"], &copied[0]["observations"]),
        (&json!(3), &json!(2))
    );
    assert_eq!(
        sandbox.text(&["--store", "copy.db", "export"]),
        sandbox.text(&["export"])
    );
    sandbox.run(&["backup", "copy.db"]).fails(1, "copy.db");
}

#[test]
fn every_command_leaves_a_single_file() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    sandbox.text(&["search", "invoice"]);
    sandbox.text(&["export", "export.jsonl"]);
    sandbox.text(&["--store", "copy.db", "import", "export.jsonl"]);
    sandbox.text(&["backup", "backup.db"]);
    sandbox.run(&["delete", "nothing"]).fails(1, "not found");
    let mut names: Vec<_> = std::fs::read_dir(sandbox.path(""))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["backup.db", "copy.db", "export.jsonl", "memory.db"]);
}

#[test]
fn purging_waits_for_nobody_when_nobody_reads() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    assert_eq!(sandbox.json(&["purge"]), [json!({"purged": true})]);
}

#[test]
fn relations_are_declared_and_listed() {
    let sandbox = Sandbox::new();
    let state = json!({"name": "lives_in", "kind": "state", "half_life_days": null});
    let event = json!({"name": "met", "kind": "event", "half_life_days": 30.0});
    assert_eq!(
        sandbox.json(&["relation", "declare", "lives_in", "state"]),
        std::slice::from_ref(&state)
    );
    assert_eq!(
        sandbox.json(&["relation", "declare", "met", "event", "--half-life", "30"]),
        std::slice::from_ref(&event)
    );
    assert_eq!(sandbox.json(&["relation", "list"]), [state, event]);
    sandbox
        .run(&["relation", "declare", "x", "state", "--half-life", "3"])
        .fails(1, "a state does not fade");
}

#[test]
fn entities_show_what_is_known() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    let entity = json!({"id": "Mira", "kind": null, "name": "Mira", "aliases": [], "attrs": null, "merged": []});
    assert_eq!(
        sandbox.json(&["entity", "get", "Mira"]),
        std::slice::from_ref(&entity)
    );
    assert_eq!(sandbox.json(&["entity", "find", "mir"]), [entity]);

    let now = sandbox.json(&["entity", "neighbors", "Mira"]);
    assert_eq!(now.len(), 1);
    assert_eq!(
        fields(&now[0]),
        [
            "count",
            "last_seen",
            "object",
            "object_name",
            "relation",
            "subject",
            "subject_name",
            "valid_from",
            "valid_to",
            "weight"
        ]
    );
    let then = sandbox.json(&[
        "entity",
        "neighbors",
        "Mira",
        "--at",
        "2025-01-01",
        "--relation",
        "lives_in",
    ]);
    assert_eq!(then[0]["object"], json!({"value": "Port Ellery"}));

    let history = sandbox.json(&["entity", "history", "Mira", "lives_in"]);
    assert_eq!(
        history[0]["edge"]["valid_to"],
        history[1]["edge"]["valid_from"]
    );

    let mentions = sandbox.json(&["link", "Did Mira call?"]);
    assert_eq!(
        mentions,
        [json!({"entity": "Mira", "name": "Mira", "text": "Mira", "start": 4, "end": 8})]
    );
    assert_eq!(sandbox.text(&["link", "Nobody"]), "");
}

#[test]
fn entities_are_merged_and_deleted() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    sandbox.text(&[
        "observe",
        "--subject",
        "M. Tolland",
        "--relation",
        "likes",
        "--value",
        "tea",
    ]);
    let merged = sandbox.json(&["entity", "merge", "Mira", "M. Tolland"]);
    assert_eq!(merged[0]["merged"], json!(["M. Tolland"]));
    assert_eq!(sandbox.json(&["entity", "neighbors", "Mira"]).len(), 2);
    let alone = sandbox.json(&["entity", "unmerge", "M. Tolland"]);
    assert_eq!(alone[0]["id"], "M. Tolland");
    assert_eq!(sandbox.json(&["entity", "neighbors", "Mira"]).len(), 1);

    let deleted = sandbox.json(&["entity", "delete", "Mira"]);
    assert_eq!(deleted[0]["observations"], 2);
    sandbox
        .run(&["entity", "get", "Mira"])
        .fails(1, "`memoryd entity find` finds ids");
}

#[test]
fn deleting_a_source_deletes_its_facts() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    assert_eq!(
        sandbox.json(&["delete", "standup"]),
        [
            json!({"passages": 2, "turns": 2, "vectors": 0, "hints": 0, "observations": 2, "entities": 1, "purged": true})
        ]
    );
    sandbox
        .run(&["delete", "standup"])
        .fails(1, "`memoryd sources` lists the ids");
    let stats = &sandbox.json(&["stats"])[0];
    assert_eq!(
        (&stats["conversations"], &stats["observations"]),
        (&json!(1), &json!(0))
    );
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_an_export() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    sandbox.text(&["export", "backup.jsonl"]);
    let metadata = std::fs::metadata(sandbox.path("backup.jsonl")).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
}

#[test]
fn an_export_imports_into_the_same_store() {
    let sandbox = Sandbox::new();
    observe_moves(&sandbox);
    let exported = sandbox.json(&["export", "backup.jsonl"]);
    let to_stdout = sandbox.text(&["export"]);
    assert_eq!(
        std::fs::read_to_string(sandbox.path("backup.jsonl")).unwrap(),
        to_stdout
    );
    sandbox
        .run(&["export", "backup.jsonl"])
        .fails(1, "already exists");

    let imported = sandbox.json(&["--store", "copy.db", "import", "backup.jsonl"]);
    for count in [
        "conversations",
        "turns",
        "passages",
        "entities",
        "observations",
        "edges",
    ] {
        assert_eq!(imported[0][count], exported[0][count], "{count}");
    }
    assert_eq!(sandbox.text(&["--store", "copy.db", "export"]), to_stdout);
    sandbox
        .run(&["--store", "copy.db", "import", "backup.jsonl"])
        .fails(1, "is not empty");

    let cut = to_stdout.lines().take(3).collect::<Vec<_>>().join("\n");
    sandbox
        .run_with(&["--store", "cut.db", "import", "-"], &cut)
        .fails(1, "line 3");
}

#[test]
fn a_missing_store_is_an_error_and_is_not_created() {
    let sandbox = Sandbox::new();
    for arguments in [
        &["search", "a"][..],
        &["open", "doc:a#0"],
        &["relation", "list"],
        &["entity", "get", "a"],
        &["link", "a"],
        &["export"],
        &["delete", "a"],
        &["sources"],
        &["show", "a"],
        &["backup", "copy.db"],
        &["purge"],
        &["stats"],
        &["mcp", "--read-only"],
    ] {
        sandbox.run(arguments).fails(1, "no store at ./memory.db");
    }
    assert!(!sandbox.path("memory.db").exists());

    sandbox.write(
        "other.txt",
        "This is a text and not a database, long enough to have a header.",
    );
    sandbox
        .run(&["--store", "other.txt", "stats"])
        .fails(1, "is not a memoryd store");
}

#[test]
fn the_flag_wins_over_the_environment() {
    let sandbox = Sandbox::new();
    sandbox.write("a.md", "Text.");
    let add = |arguments: &[&str]| {
        let status = sandbox
            .command(arguments)
            .env("MEMORYD_STORE", "environment.db")
            .output()
            .unwrap()
            .status;
        assert!(status.success());
    };
    add(&["add", "a.md"]);
    assert!(sandbox.path("environment.db").exists());
    add(&["add", "a.md", "--store", "flag.db"]);
    assert!(sandbox.path("flag.db").exists());
    assert!(!sandbox.path("memory.db").exists());
}

#[test]
fn wrong_arguments_exit_with_2_and_one_line() {
    let sandbox = Sandbox::new();
    for (arguments, reason) in [
        (&["serch", "a"][..], "a similar subcommand exists: 'search'"),
        (&["search"], "<QUERY>"),
        (&["search", "a", "--mode", "x"], "ask, inject"),
        (
            &["search", "a", "--after", "soon"],
            "not a date like 2026-03-01",
        ),
        (&["open", "a"], "expected doc:<source>#<n>"),
        (&["observe", "--subject", "a"], "--relation <NAME>"),
        (&["observe", "--value", "a"], "--subject <ID>"),
        (
            &[
                "observe",
                "--subject",
                "a",
                "--relation",
                "b",
                "--value",
                "c",
                "--entity",
                "d",
            ],
            "cannot be used with",
        ),
    ] {
        sandbox.run(arguments).fails(2, reason);
    }
}

#[test]
fn without_a_command_the_help_is_shown() {
    let sandbox = Sandbox::new();
    for arguments in [&[][..], &["entity"], &["relation"]] {
        let outcome = sandbox.run(arguments);
        assert_eq!((outcome.code, outcome.stdout.as_str()), (2, ""));
        assert!(outcome.stderr.contains("Usage: memoryd"));
    }
    assert!(sandbox.text(&["--help"]).contains("Usage: memoryd"));
    assert_eq!(
        sandbox.text(&["--version"]),
        "memoryd 0.1.0
"
    );
}

#[test]
fn colours_need_a_terminal_or_a_wish() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    assert!(!sandbox.text(&["sources"]).contains('\u{1b}'));
    let forced = |no_color: &str| {
        let output = sandbox
            .command(&["sources"])
            .env("CLICOLOR_FORCE", "1")
            .env("NO_COLOR", no_color)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().contains('\u{1b}')
    };
    assert!(forced(""));
    assert!(!forced("1"));
}

#[test]
fn a_search_can_go_without_a_budget_and_filter_by_metadata() {
    let sandbox = Sandbox::new();
    let long = "The heron nests by the weir. ".repeat(300);
    let line = |conversation: &str, collection: &str, text: &str, call: i32| {
        json!({
            "conversation": conversation, "role": "tool", "text": text, "collection": collection,
            "metadata": {"call": call}, "time": "2026-03-01T09:00:00Z",
        })
        .to_string()
    };
    let log = [
        line("a", "mira/planner", &long, 1),
        line("b", "mirabel", "A heron.", 2),
    ];
    let imported = sandbox.run_with(&["import-chat", "-"], &log.join("\n"));
    assert_eq!(imported.code, 0, "{}", imported.stderr);

    let chars = |hits: &[Value]| -> usize {
        let texts = hits.iter().map(|hit| hit["text"].as_str().unwrap());
        texts.map(|text| text.chars().count()).sum()
    };
    let within = sandbox.json(&["search", "heron", "--budget", "500"]);
    assert!(chars(&within) <= 500);
    assert!(chars(&sandbox.json(&["search", "heron", "--no-budget"])) > 3000);
    sandbox
        .run(&["search", "heron", "--no-budget", "--budget", "5"])
        .fails(2, "cannot be used with");

    let found = |arguments: &[&str]| {
        let hits = sandbox.json(&[&["search", "heron"], arguments].concat());
        hits.iter()
            .map(|hit| hit["source"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&["--collection-prefix", "mira"]), ["a"]);
    assert_eq!(found(&["--metadata", "call=2"]), ["b"]);
    assert!(found(&["--metadata", "call=\"2\""]).is_empty());
}

#[test]
fn a_single_turn_and_a_single_fact_are_deleted() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox);
    observe_moves(&sandbox);
    let before = sandbox.json(&["stats"]).remove(0);
    let count = |stats: &Value, what: &str| stats[what].as_u64().unwrap();
    let turn = sandbox
        .json(&["search", "heron"])
        .first()
        .map(|hit| hit["reference"].clone());
    let turn = turn.unwrap_or_else(|| sandbox.json(&["search", "the"])[0]["reference"].clone());
    let deleted = sandbox
        .json(&["delete", "--turn", turn.as_str().unwrap()])
        .remove(0);
    assert_eq!(deleted["turns"], 1);
    let after = sandbox.json(&["stats"]).remove(0);
    assert_eq!(count(&after, "turns"), count(&before, "turns") - 1);

    let fact = [
        "observe",
        "--subject",
        "Bram",
        "--relation",
        "likes",
        "--value",
        "figs",
        "--at",
        "2026-03-01",
    ];
    sandbox.json(&fact);
    let facts = count(&sandbox.json(&["stats"]).remove(0), "observations");
    let removed = sandbox.json(&[&fact[..], &["--remove"]].concat()).remove(0);
    assert_eq!(removed["observations"], 1);
    assert_eq!(
        count(&sandbox.json(&["stats"]).remove(0), "observations"),
        facts - 1
    );
    sandbox
        .run(&[&fact[..], &["--remove"]].concat())
        .fails(1, "not found");
    sandbox
        .run(&[&fact[..7], &["--remove"]].concat())
        .fails(2, "--at");
}

#[test]
fn a_search_prints_text_for_a_prompt() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox);
    let text = sandbox.text(&["search", "invoice export", "--context"]);
    assert_eq!(
        text,
        "## Standup, Monday, 2026-03-02\n\
         Mira: The invoice export is slow again.\n\
         assistant: The nightly backup runs at the same time.\n"
    );
    let found = sandbox
        .json(&["search", "invoice export", "--context"])
        .remove(0);
    assert_eq!(found["text"], text.trim_end());
    assert_eq!(found["hits"].as_array().unwrap().len(), 2);
    assert_eq!(sandbox.text(&["search", "zeppelin", "--context"]), "");
}

#[test]
fn hints_find_what_the_words_do_not() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    let pending = sandbox.json(&["hints", "pending", "--limit", "9"]);
    assert_eq!(pending.len(), 3);
    assert_eq!(pending[0]["reference"], "turn:standup#0");

    assert!(sandbox.json(&["search", "plumber"]).is_empty());
    let hints = r#"{"target":{"item":"turn:leak#0"},"text":"plumber, pipe"}
{"target":{"source":"standup"},"text":"accounting"}"#;
    let written = sandbox
        .run_with(&["--json", "hints", "put", "-"], hints)
        .json();
    assert_eq!(written, [json!({"changed": 2})]);
    let hits = sandbox.json(&["search", "plumber"]);
    assert_eq!(references(&hits), ["turn:leak#0"]);
    assert!(!hits[0].to_string().contains("plumber"));
    assert_eq!(sandbox.json(&["search", "accounting"]).len(), 2);

    let deleted = sandbox.json(&["hints", "delete", "standup", "turn:leak#0"]);
    assert_eq!(deleted[0]["hints"], 2);
    assert!(sandbox.json(&["search", "accounting"]).is_empty());
}

#[test]
fn a_rewritten_log_replaces_the_stored_one() {
    let sandbox = Sandbox::new();
    let line = |key: &str, text: &str| {
        json!({"conversation": "c", "role": "user", "key": key, "text": text}).to_string() + "\n"
    };
    let log = line("a", "The ferry leaves at nine.") + &line("b", "Noted.");
    sandbox
        .run_with(&["--json", "import-chat", "-"], &log)
        .json();
    let edited = line("a", "The ferry leaves at ten.");
    let import = ["--json", "import-chat", "-", "--replace"];
    let stored = sandbox.run_with(&import, &edited).json().remove(0);
    assert_eq!(
        (&stored["changed"], &stored["removed"]),
        (&json!(1), &json!(1))
    );
    let hits = sandbox.json(&["search", "ferry"]);
    assert_eq!(
        (&hits[0]["key"], &hits[0]["reference"]),
        (&json!("a"), &json!("turn:c#0"))
    );
}

#[test]
fn typeahead_needs_its_index() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    let typed = ["search", "inv expo", "--mode", "typeahead"];
    sandbox.run(&typed).fails(1, "memoryd typeahead on");
    assert_eq!(sandbox.json(&["typeahead", "on"])[0]["typeahead"], true);
    assert_eq!(references(&sandbox.json(&typed)), ["turn:standup#0"]);
    sandbox.text(&["typeahead", "off"]);
    sandbox.run(&typed).fails(1, "memoryd typeahead on");
}

#[test]
fn several_stores_are_searched_together() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    let private = sandbox.path("private.db");
    let private = private.to_str().unwrap();
    let secret = r#"{"conversation":"standup","role":"user","text":"The export bores me.","metadata":{"id":7}}"#;
    let import = ["--json", "--store", private, "import-chat", "-"];
    sandbox.run_with(&import, secret).json();

    let also = format!("private={private}");
    let search = ["search", "export", "--also", &also, "--with-metadata"];
    let hits = sandbox.json(&search);
    let stores: Vec<_> = hits
        .iter()
        .map(|hit| hit["store"].as_str().unwrap())
        .collect();
    assert!(
        stores.contains(&"main") && stores.contains(&"private"),
        "{stores:?}"
    );
    let secret = hits.iter().find(|hit| hit["store"] == "private").unwrap();
    assert_eq!(secret["turn_metadata"]["id"], 7);
    let text = sandbox.text(&[
        "search",
        "export",
        "--also",
        &also,
        "--context",
        "--shared-statistics",
    ]);
    assert!(text.contains("(private)"), "{text}");
    let missing = ["search", "export", "--also", "x=nowhere.db"];
    sandbox.run(&missing).fails(1, "no store at nowhere.db");
}

#[test]
fn preferred_collections_come_first_among_the_recent() {
    let sandbox = Sandbox::new();
    import_chat(&sandbox).json();
    let recent = |more: &[&str]| {
        let mut arguments = vec!["search", "zebra", "--recent", "1"];
        arguments.extend(more);
        references(&sandbox.json(&arguments)).concat()
    };
    assert_eq!(recent(&[]), "turn:leak#0");
    assert_eq!(recent(&["--recent-collection", "work"]), "turn:standup#1");
}
