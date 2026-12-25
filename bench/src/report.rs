//! Tables in Markdown from the JSON files of a run.

use std::fmt::Write;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use memoryd::Mode;

use crate::arm::Arm;
use crate::compare;
use crate::data::Split;
use crate::embed::Model;
use crate::fixture::Comparison;
use crate::memory::Settings;
use crate::provenance::Provenance;
use crate::run::{ANSWERABLE, ArmSummary, DatasetSummary, Summary, UNTUNED};
use crate::speed::{Latency, Speed, System};
use crate::tune::{GatePoint, Stage, Sweep, Tuned};

const BEGIN: &str = "<!-- results: begin -->\n";
const END: &str = "<!-- results: end -->\n";

/// Column titles and the metrics below them.
type Columns = [(&'static str, &'static str)];

const SESSIONS: &Columns = &[
    ("any@1", "session.any@1"),
    ("any@5", "session.any@5"),
    ("all@1", "session.all@1"),
    ("all@3", "session.all@3"),
    ("all@5", "session.all@5"),
    ("all@10", "session.all@10"),
    ("share@5", "session.share@5"),
    ("MRR", "session.mrr"),
    ("nDCG@10", "session.ndcg@10"),
];

const TURNS: &Columns = &[
    ("any@1", "turn.any@1"),
    ("any@5", "turn.any@5"),
    ("all@5", "turn.all@5"),
    ("all@10", "turn.all@10"),
    ("share@1", "turn.share@1"),
    ("share@3", "turn.share@3"),
    ("share@5", "turn.share@5"),
    ("share@10", "turn.share@10"),
    ("MRR", "turn.mrr"),
    ("nDCG@10", "turn.ndcg@10"),
];

const DELIVERED: &Columns = &[
    ("ask any", "ask.turn.any"),
    ("ask share", "ask.turn.share"),
    ("ask characters", "ask.chars"),
    ("ask nothing", "ask.nothing"),
    ("ask foreign nothing", "ask.foreign.nothing"),
    ("inject any", "inject.turn.any"),
    ("inject characters", "inject.chars"),
    ("inject nothing", "inject.nothing"),
    ("inject foreign nothing", "inject.foreign.nothing"),
];

const BY_KIND: &Columns = &[
    ("session all@5", "session.all@5"),
    ("session share@10", "session.share@10"),
    ("turn share@5", "turn.share@5"),
    ("turn share@10", "turn.share@10"),
    ("turn nDCG@10", "turn.ndcg@10"),
    ("ask share", "ask.turn.share"),
    ("ask nothing", "ask.nothing"),
];

/// Replaces what is between the markers in a document by the tables of the results in `folder`.
pub fn write_into(folder: &Path, document: &Path) -> Result<()> {
    let text =
        fs::read_to_string(document).with_context(|| format!("reading {}", document.display()))?;
    let (before, rest) = text
        .split_once(BEGIN)
        .context("the document has no begin marker")?;
    let (_, after) = rest
        .split_once(END)
        .context("the document has no end marker")?;
    let tables = all(folder)?;
    fs::write(document, format!("{before}{BEGIN}\n{tables}\n{END}{after}"))?;
    Ok(())
}

/// Every table there are results for.
pub fn all(folder: &Path) -> Result<String> {
    let mut text = String::new();
    if let Ok(json) = fs::read_to_string(folder.join("summary.json")) {
        text += &tables(&serde_json::from_str(&json)?);
    }
    if let Ok(json) = fs::read_to_string(folder.join("tuning.json")) {
        text += &tuning(&serde_json::from_str(&json)?);
    }
    if let Ok(json) = fs::read_to_string(folder.join("fixtures.json")) {
        text += &fixtures(&serde_json::from_str(&json)?);
    }
    if let Ok(json) = fs::read_to_string(folder.join("speed.json")) {
        text += &speed(&serde_json::from_str(&json)?);
    }
    anyhow::ensure!(!text.is_empty(), "no results in {}", folder.display());
    Ok(text.trim_end().to_owned() + "\n")
}

pub fn tables(summary: &Summary) -> String {
    let mut text = String::from("### Configuration\n\n");
    origin(&mut text, &summary.provenance);
    for (name, settings) in &summary.settings {
        let json = serde_json::to_string_pretty(settings).unwrap_or_default();
        push(
            &mut text,
            format_args!(
                "\n<details><summary>Settings: {name}</summary>\n\n```json\n{json}\n```\n\n</details>\n"
            ),
        );
    }
    if !summary.models.is_empty() {
        text.push_str(
            "\nEmbedding models, on passages of at most 900 characters.\n\n\
             | model | threads | passages/s | question, ms |\n\
             |---|---:|---:|---:|\n",
        );
        for model in &summary.models {
            push(
                &mut text,
                format_args!(
                    "| {} | {} | {:.0} | {:.3} |\n",
                    model.name,
                    model.speed.threads,
                    model.speed.passages_per_second,
                    model.speed.question_ms
                ),
            );
        }
    }
    overview(&mut text, &summary.datasets);
    for dataset in &summary.datasets {
        self::dataset(&mut text, dataset);
    }
    text
}

/// The arms with the current settings on the test half of every benchmark.
fn overview(text: &mut String, datasets: &[DatasetSummary]) {
    const COLUMNS: &Columns = &[
        ("sessions all@5", "session.all@5"),
        ("turns share@10", "turn.share@10"),
        ("turns nDCG@10", "turn.ndcg@10"),
        ("share in 4000 characters", "ask.turn.share"),
    ];
    text.push_str("\n### Overview, test half\n");
    for dataset in datasets {
        push(text, format_args!("\n{}\n\n", title(&dataset.name)));
        header(text, &["arm", "settings", "questions"], COLUMNS);
        for result in &dataset.results {
            if result.settings != UNTUNED {
                kind_row(
                    text,
                    result,
                    Split::Test,
                    ANSWERABLE,
                    COLUMNS,
                    &result.settings,
                );
            }
        }
    }
}

fn dataset(text: &mut String, dataset: &DatasetSummary) {
    push(
        text,
        format_args!(
            "\n### {}\n\n{} histories, {} sessions, {} turns; {} evidence labels name no turn.\n",
            title(&dataset.name),
            dataset.instances,
            dataset.sessions,
            dataset.turns,
            dataset.unresolved_evidence
        ),
    );
    for (split, name) in [
        (Split::Test, "test half"),
        (Split::Development, "development half"),
    ] {
        if split == Split::Development {
            text.push_str("\n<details><summary>Development half</summary>\n");
        }
        for (level, columns) in [
            ("sessions", SESSIONS),
            ("turns", TURNS),
            ("delivered", DELIVERED),
        ] {
            push(text, format_args!("\n#### {level}, {name}\n\n"));
            header(text, &["arm", "settings", "questions"], columns);
            for result in &dataset.results {
                kind_row(text, result, split, ANSWERABLE, columns, &result.settings);
            }
        }
        push(text, format_args!("\n#### by question type, {name}\n\n"));
        header(text, &["arm", "type", "questions"], BY_KIND);
        for result in dataset
            .results
            .iter()
            .filter(|result| result.settings != UNTUNED)
        {
            for group in &result.groups {
                if group.split == split && group.kind != ANSWERABLE {
                    kind_row(text, result, split, &group.kind, BY_KIND, &group.kind);
                }
            }
        }
        if split == Split::Development {
            text.push_str("\n</details>\n");
        }
    }
    text.push_str(
        "\n#### Differences on the test half\n\nMean of the paired differences with a 95% bootstrap interval.\n\n\
         | system | compared with | metric | difference | interval |\n|---|---|---|---:|---:|\n",
    );
    for difference in &dataset.differences {
        push(
            text,
            format_args!(
                "| {} | {} | {} | {:+.3} | {:+.3} to {:+.3} |\n",
                system(&difference.of),
                system(&difference.to),
                difference.metric,
                difference.mean,
                difference.low,
                difference.high
            ),
        );
    }
    text.push_str(
        "\n#### Time\n\nMilliseconds per history (ingest, without computing vectors) and per question with the default limit and budget.\n\n\
         | arm | settings | ingest p50 | query p50 | query p95 |\n|---|---|---:|---:|---:|\n",
    );
    for result in &dataset.results {
        push(
            text,
            format_args!(
                "| {} | {} | {:.1} | {:.2} | {:.2} |\n",
                result.arm.label(),
                result.settings,
                result.ingest_ms_p50,
                result.query_ms_p50,
                result.query_ms_p95
            ),
        );
    }
}

fn header(text: &mut String, fixed: &[&str], columns: &Columns) {
    let names = fixed.iter().chain(columns.iter().map(|(title, _)| title));
    push(
        text,
        format_args!("| {} |\n", names.copied().collect::<Vec<_>>().join(" | ")),
    );
    push(
        text,
        format_args!("|---|---|{}\n", "---:|".repeat(columns.len() + 1)),
    );
}

fn kind_row(
    text: &mut String,
    result: &ArmSummary,
    split: Split,
    kind: &str,
    columns: &Columns,
    second: &str,
) {
    let group = result
        .groups
        .iter()
        .find(|group| group.split == split && group.kind == kind);
    let Some(group) = group else { return };
    push(
        text,
        format_args!(
            "| {} | {second} | {} |",
            result.arm.label(),
            group.questions
        ),
    );
    for (_, metric) in columns {
        match group.means.get(*metric) {
            Some(value) if metric.ends_with("chars") => push(text, format_args!(" {value:.0} |")),
            Some(value) => push(text, format_args!(" {value:.3} |")),
            None => text.push_str(" - |"),
        }
    }
    text.push('\n');
}

fn tuning(tuned: &Tuned) -> String {
    let mut text = String::from("\n### Tuning, development half\n\n");
    origin(&mut text, &tuned.provenance);
    text.push_str(
        "\n| stage | constant | value taken | LongMemEval | LoCoMo | mean before | mean after |\n\
         |---|---|---:|---:|---:|---:|---:|\n",
    );
    let mut before: Option<(Stage, f64)> = None;
    for trial in tuned.trials.iter().filter(|trial| trial.chosen) {
        // Every stage has an objective of its own, so the first step of one has nothing to be compared with here.
        let previous = before
            .filter(|(stage, _)| *stage == trial.stage)
            .map_or("-".to_owned(), |(_, mean)| format!("{mean:.4}"));
        push(
            &mut text,
            format_args!(
                "| {:?} | {} | {} | {:.4} | {:.4} | {previous} | {:.4} |\n",
                trial.stage,
                trial.parameter,
                trial.value,
                trial.score.longmemeval,
                trial.score.locomo,
                trial.score.mean()
            ),
        );
        before = Some((trial.stage, trial.score.mean()));
    }
    text.push_str(
        "\n<details><summary>Every value that was tried</summary>\n\n\
         | stage | pass | constant | value | LongMemEval | LoCoMo | mean | fixture | mixed fixture | taken |\n\
         |---|---:|---|---:|---:|---:|---:|---:|---:|---|\n",
    );
    for trial in &tuned.trials {
        push(
            &mut text,
            format_args!(
                "| {:?} | {} | {} | {} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} | {} |\n",
                trial.stage,
                trial.pass,
                trial.parameter,
                trial.value,
                trial.score.longmemeval,
                trial.score.locomo,
                trial.score.mean(),
                trial.score.fixtures[0],
                trial.score.fixtures[1],
                if trial.chosen { "yes" } else { "" }
            ),
        );
    }
    text.push_str("\n</details>\n");
    for sweep in &tuned.sweeps {
        self::sweep(&mut text, sweep, &tuned.result);
    }
    for threshold in &tuned.thresholds {
        let value = threshold
            .similarity
            .map_or("none".to_owned(), |value| format!("{value:.2}"));
        push(
            &mut text,
            format_args!(
                "\nSimilarity threshold for {} in `Mode::{:?}`: {value}.\n",
                threshold.model.name(),
                threshold.mode
            ),
        );
    }
    text
}

fn fixtures(comparison: &Comparison) -> String {
    let mut text = String::from("\n### Fixtures\n\n");
    origin(&mut text, &comparison.provenance);
    text.push_str(
        "\n| corpus | vectors | settings | ask recall@5 | ask first | documents recall@5 | documents first | \
         ask nothing | inject recall@5 | inject nothing |\n|---|---|---|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for row in &comparison.rows {
        push(
            &mut text,
            format_args!(
                "| {} | {} | {} |",
                row.corpus,
                row.vectors.map_or("none", Model::name),
                row.settings
            ),
        );
        for (metrics, name) in [
            (&row.ask, "recall@5"),
            (&row.ask, "first"),
            (&row.ask, "documents.recall@5"),
            (&row.ask, "documents.first"),
            (&row.ask, "nothing"),
            (&row.inject, "recall@5"),
            (&row.inject, "nothing"),
        ] {
            match metrics.get(name) {
                Some(value) => push(&mut text, format_args!(" {value:.3} |")),
                None => text.push_str(" - |"),
            }
        }
        text.push('\n');
    }
    text
}

/// The gates for the settings that were taken. What the others reached is in the JSON file.
fn sweep(text: &mut String, sweep: &Sweep, result: &Settings) {
    let series = &sweep.series;
    let terms = match series.mode {
        Mode::Inject => result.tuning.inject_min_terms,
        _ => 1,
    };
    let (best, is_taken) = (
        sweep
            .points
            .iter()
            .map(GatePoint::balance)
            .fold(0.0, f64::max),
        series.evidence_terms == result.tuning.evidence_terms && series.min_terms == terms,
    );
    let what = series.model.map_or("evidence".to_owned(), |model| {
        format!("similarity, {}", model.name())
    });
    push(
        text,
        format_args!(
            "\nGates on {what}, `Mode::{:?}`, `evidence_terms` {}, at least {} terms: best balance {best:.3}.\n",
            series.mode, series.evidence_terms, series.min_terms
        ),
    );
    if !is_taken {
        return;
    }
    text.push_str("\n| gate |");
    let corpora = sweep.points.first().map_or(&[][..], |point| &point.corpora);
    for corpus in corpora {
        push(
            text,
            format_args!(" {0} found | {0} foreign nothing |", corpus.name),
        );
        if corpus.unanswerable_nothing.is_some() {
            push(
                text,
                format_args!(" {} unanswerable nothing |", corpus.name),
            );
        }
    }
    let columns: usize = corpora
        .iter()
        .map(|corpus| 2 + usize::from(corpus.unanswerable_nothing.is_some()))
        .sum();
    push(
        text,
        format_args!(
            " mean found | balance |\n|---:|{}\n",
            "---:|".repeat(columns + 2)
        ),
    );
    for point in &sweep.points {
        push(text, format_args!("| {:.2} |", point.gate));
        for corpus in &point.corpora {
            push(
                text,
                format_args!(" {:.3} | {:.3} |", corpus.found, corpus.foreign_nothing),
            );
            if let Some(nothing) = corpus.unanswerable_nothing {
                push(text, format_args!(" {nothing:.3} |"));
            }
        }
        push(
            text,
            format_args!(" {:.3} | {:.3} |\n", point.found(), point.balance()),
        );
    }
}

/// Every system on every split and question type, and what it costs.
pub fn comparison(comparison: &compare::Comparison) -> String {
    const MAIN: &Columns = &[
        ("sessions all@5", "session.all@5"),
        ("turns share@10", "turn.share@10"),
        ("turns nDCG@10", "turn.ndcg@10"),
        ("evidence in 4000 characters", "filled.turn.share"),
        ("evidence by default", "default.turn.share"),
        ("characters by default", "default.chars"),
    ];
    let mut text = format!("\n### {}\n", title(&comparison.dataset));
    for (split, name) in [
        (Split::Test, "test half"),
        (Split::Development, "development half"),
    ] {
        let has_questions = |system: &compare::SystemSummary| {
            system.groups.iter().any(|group| group.split == split)
        };
        if !comparison.systems.iter().any(has_questions) {
            continue;
        }
        push(
            &mut text,
            format_args!("\n#### All answerable questions, {name}\n\n"),
        );
        text.push_str("| system | questions |");
        for (title, _) in MAIN {
            push(&mut text, format_args!(" {title} |"));
        }
        push(
            &mut text,
            format_args!("\n|---|{}\n", "---:|".repeat(MAIN.len() + 1)),
        );
        for (index, system) in comparison.systems.iter().enumerate() {
            let group = system
                .groups
                .iter()
                .find(|group| group.split == split && group.kind == ANSWERABLE);
            let Some(group) = group else { continue };
            push(
                &mut text,
                format_args!("| {} | {} |", system.label, group.questions),
            );
            for (_, metric) in MAIN {
                let value = group.means.get(*metric).copied().unwrap_or(f64::NAN);
                if metric.ends_with("chars") {
                    push(&mut text, format_args!(" {value:.0} |"));
                    continue;
                }
                push(&mut text, format_args!(" {value:.3}"));
                if index > 0
                    && let Some([mean, low, high]) = group.differences.get(*metric)
                {
                    push(
                        &mut text,
                        format_args!(" ({mean:+.3}, {low:+.3} to {high:+.3})"),
                    );
                }
                text.push_str(" |");
            }
            text.push('\n');
        }
        for metric in ["filled.turn.share", "turn.share@10", "session.all@5"] {
            by_kind(&mut text, comparison, split, metric, name);
        }
    }
    text.push_str(
        "\n#### Cost\n\n| system | version | ingest per history, ms | ingest in total, s | disk, MB | \
         turns not stored | query p50, ms | query p95, ms |\n|---|---|---:|---:|---:|---:|---:|---:|\n",
    );
    for system in &comparison.systems {
        push(
            &mut text,
            format_args!(
                "| {} | {} | {:.0} | {:.0} | {:.0} | {} | {:.1} | {:.1} |\n",
                system.label,
                system.version,
                system.ingest_ms_p50,
                system.ingest_ms_total / 1000.0,
                system.megabytes_total,
                system.failed_turns,
                system.query_ms_p50,
                system.query_ms_p95
            ),
        );
    }
    text
}

fn by_kind(
    text: &mut String,
    comparison: &compare::Comparison,
    split: Split,
    metric: &str,
    name: &str,
) {
    let Some(first) = comparison.systems.first() else {
        return;
    };
    let kinds: Vec<(&str, usize)> = first
        .groups
        .iter()
        .filter(|group| {
            group.split == split && group.kind != ANSWERABLE && group.means.contains_key(metric)
        })
        .map(|group| (group.kind.as_str(), group.questions))
        .collect();
    push(
        text,
        format_args!("\n`{metric}` by question type, {name}\n\n| system |"),
    );
    for (kind, questions) in &kinds {
        push(text, format_args!(" {kind} ({questions}) |"));
    }
    push(
        text,
        format_args!("\n|---|{}\n", "---:|".repeat(kinds.len())),
    );
    for system in &comparison.systems {
        push(text, format_args!("| {} |", system.label));
        for (kind, _) in &kinds {
            let group = system
                .groups
                .iter()
                .find(|group| group.split == split && group.kind == *kind);
            match group.and_then(|group| group.means.get(metric)) {
                Some(value) => push(text, format_args!(" {value:.3} |")),
                None => text.push_str(" - |"),
            }
        }
        text.push('\n');
    }
}

fn speed(speed: &Speed) -> String {
    let mut text = String::from("\n### Speed\n\n");
    origin(&mut text, &speed.provenance);
    text.push_str(
        "\nLatencies are p50 / p95 / p99 in milliseconds.\n\n\
         | passages | system | ingest, passages/s | in batches, passages/s | text, MiB | file, MiB | short query | long query |\n\
         |---:|---|---:|---:|---:|---:|---:|---:|\n",
    );
    for size in &speed.sizes {
        let mut line = |name: &str, system: &System| {
            push(
                &mut text,
                format_args!(
                    "| {} | {name} | {:.0} | {:.0} | {:.0} | {:.0} | {} | {} |\n",
                    size.passages,
                    size.passages as f64 / system.ingest_seconds,
                    size.passages as f64 / system.batch_ingest_seconds,
                    size.text_mib,
                    system.file_mib,
                    percentiles(&system.short),
                    percentiles(&system.long)
                ),
            );
        };
        line("memoryd", &size.memoryd);
        line(Arm::Baseline.label(), &size.baseline);
    }
    text.push_str(
        "\n| passages | vectors stored/s | file with vectors, MiB | first dense search, ms | dense search | short query and vector | long query and vector | \
         short, vector, reranker |\n|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for size in &speed.sizes {
        push(
            &mut text,
            format_args!(
                "| {} | {:.0} | {:.0} | {:.1} | {} | {} | {} | {} |\n",
                size.passages,
                size.passages as f64 / size.vector_store_seconds,
                size.file_mib_with_vectors,
                size.first_dense_ms,
                percentiles(&size.dense),
                percentiles(&size.hybrid_short),
                percentiles(&size.hybrid_long),
                size.reranked_short
                    .as_ref()
                    .map_or("-".to_owned(), percentiles)
            ),
        );
    }
    text.push_str(
        "\nThe same text as turns of conversations, words only.\n\n\
         | turns | stored/s | short query | long query |\n|---:|---:|---:|---:|\n",
    );
    for size in &speed.sizes {
        push(
            &mut text,
            format_args!(
                "| {} | {:.0} | {} | {} |\n",
                size.passages,
                size.passages as f64 / size.turns_ingest_seconds,
                percentiles(&size.turns_short),
                percentiles(&size.turns_long)
            ),
        );
    }
    text += &additions(speed);
    text
}

/// What version 0.2 added, for results that have it.
fn additions(speed: &Speed) -> String {
    let mut text = String::new();
    for size in &speed.sizes {
        let (Some(common), Some(typeahead), Some(hints)) =
            (&size.common, &size.typeahead, &size.hints)
        else {
            continue;
        };
        if text.is_empty() {
            text.push_str(
                "\n| passages | five common words | typeahead index: built in, s | adds, MiB | start of a word | \
                 word and start of another | ten words of hints for a passage, ms | bytes in the file |\n\
                 |---:|---:|---:|---:|---:|---:|---:|---:|\n",
            );
        }
        push(
            &mut text,
            format_args!(
                "| {} | {} | {:.1} | {:.0} | {} | {} | {:.2} | {:.0} |\n",
                size.passages,
                percentiles(common),
                typeahead.build_seconds,
                typeahead.adds_mib,
                percentiles(&typeahead.starts),
                percentiles(&typeahead.two_words),
                hints.seconds * 1000.0 / hints.passages as f64,
                hints.adds_mib * f64::from(1 << 20) / hints.passages as f64,
            ),
        );
    }
    text
}

fn percentiles(latency: &Latency) -> String {
    format!(
        "{:.2} / {:.2} / {:.2}",
        latency.p50, latency.p95, latency.p99
    )
}

fn origin(text: &mut String, provenance: &Provenance) {
    let machine = &provenance.machine;
    push(
        text,
        format_args!(
            "- Commit: `{}`{}, sources `{}`\n- Date: {}\n- Machine: {}, {} cores, {}{}\n- Compiler: {}\n",
            provenance.commit,
            if provenance.modified {
                " with later changes"
            } else {
                ""
            },
            &provenance.sources[..16.min(provenance.sources.len())],
            provenance.date,
            machine.cpu,
            machine.cores,
            machine
                .memory_gib
                .map_or_else(String::new, |size| format!("{size} GiB, ")),
            machine.os,
            provenance.rustc
        ),
    );
}

fn system((settings, arm): &(String, Arm)) -> String {
    match arm {
        Arm::Baseline => arm.label().to_owned(),
        _ => format!("{}, {settings}", arm.label()),
    }
}

fn title(dataset: &str) -> &str {
    match dataset {
        "longmemeval" => "LongMemEval-S (cleaned)",
        "locomo" => "LoCoMo",
        other => other,
    }
}

/// Writing to a string cannot fail.
fn push(text: &mut String, arguments: std::fmt::Arguments<'_>) {
    let _ = text.write_fmt(arguments);
}
