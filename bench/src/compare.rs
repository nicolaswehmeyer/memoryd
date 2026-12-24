//! Comparison with other systems: the datasets as neutral files, and one way to score what any system returned.
//!
//! An adapter in `bench/compare` reads the exported histories, asks its system every question and writes one JSON object
//! per line, see [`Line`]. memoryd and the baseline write the same lines, so that all are scored by the same code.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use memoryd::{Query, Rendering};
use serde::{Deserialize, Serialize};

use crate::baseline::Baseline;
use crate::data::{Dataset, Instance, Question, Split, TurnId};
use crate::embed::{Embedder, Reranker};
use crate::memory::{Memory, Settings};
use crate::metrics::{Metrics, Ranked, means, paired_difference, percentile, ranking};
use crate::run::{ANSWERABLE, milliseconds, write_json};

/// How many hits every system is asked for.
const DEPTH: usize = 50;
/// Characters of context every system may fill.
const BUDGET: usize = 4000;
/// A turn counts as returned when at least this much of it is there, or half of it if it is shorter.
const ENOUGH_CHARS: usize = 200;

#[derive(Serialize)]
struct ExportedInstance<'a> {
    id: &'a str,
    sessions: Vec<ExportedSession<'a>>,
    questions: Vec<ExportedQuestion<'a>>,
}

#[derive(Serialize)]
struct ExportedSession<'a> {
    time: String,
    turns: Vec<ExportedTurn<'a>>,
}

#[derive(Serialize)]
struct ExportedTurn<'a> {
    role: &'a str,
    author: Option<&'a str>,
    text: &'a str,
}

#[derive(Serialize)]
struct ExportedQuestion<'a> {
    id: &'a str,
    kind: &'a str,
    split: Split,
    text: &'a str,
    time: String,
    answerable: bool,
    answer: &'a str,
}

/// Writes a dataset, one history per line. The evidence goes into a file of its own, which no adapter reads.
pub fn export(dataset: &Dataset, folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    let path = folder.join(format!("{}.jsonl", dataset.name));
    let mut writer = BufWriter::new(fs::File::create(&path)?);
    for instance in &dataset.instances {
        let exported = ExportedInstance {
            id: &instance.id,
            sessions: instance
                .sessions
                .iter()
                .map(|session| ExportedSession {
                    time: session.time.to_string(),
                    turns: session
                        .turns
                        .iter()
                        .map(|turn| ExportedTurn {
                            role: &turn.role,
                            author: turn.author.as_deref(),
                            text: &turn.text,
                        })
                        .collect(),
                })
                .collect(),
            questions: instance
                .questions
                .iter()
                .map(|question| ExportedQuestion {
                    id: &question.id,
                    kind: &question.kind,
                    split: Split::of(&question.id),
                    text: &question.text,
                    time: question.time.to_string(),
                    answerable: question.answerable,
                    answer: &question.answer,
                })
                .collect(),
        };
        serde_json::to_writer(&mut writer, &exported)?;
        writeln!(writer)?;
    }
    writer.flush()?;
    println!("{}", path.display());
    let evidence: BTreeMap<&str, Vec<(usize, usize)>> = dataset
        .instances
        .iter()
        .flat_map(|instance| &instance.questions)
        .map(|question| {
            let turns = question.gold_turns.iter();
            let turns = turns.map(|id| (id.session, id.turn)).collect();
            (question.id.as_str(), turns)
        })
        .collect();
    write_json(
        &folder.join(format!("{}.evidence.json", dataset.name)),
        &evidence,
    )
}

/// One line of an adapter's output.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Line {
    /// First line: what ran.
    System {
        name: String,
        version: String,
        /// Anything that is needed to repeat the run.
        settings: serde_json::Value,
        /// Characters a call without a limit returns at most, if the system has such a budget.
        #[serde(default)]
        default_budget: Option<usize>,
    },
    Ingest {
        instance: String,
        ms: f64,
        bytes: u64,
        /// Turns the system did not store.
        #[serde(default)]
        failed: usize,
    },
    Query {
        question: String,
        ms: f64,
        /// Up to [`DEPTH`] hits.
        hits: Vec<Hit>,
        /// How many of them, from the first on, a call without a limit returns.
        default_hits: usize,
        /// The text the system itself writes for a prompt, if it does.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<String>,
    },
    /// Everything about a history was written, so an interrupted run can go on behind it.
    Done { instance: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Hit {
    chars: usize,
    /// The turns whose text is in the hit, in its order.
    spans: Vec<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

/// Part of a turn in the text of a hit, in characters.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Span {
    session: usize,
    turn: usize,
    /// Where it starts in the hit.
    start: usize,
    chars: usize,
}

/// How memoryd is run for a comparison.
pub struct Own<'a> {
    pub label: &'a str,
    pub settings: Settings,
    pub embedder: Option<&'a Embedder>,
    pub reranker: Option<&'a Reranker>,
    pub min_similarity: Option<f64>,
}

impl Own<'_> {
    /// Asks every question and writes the hits like an adapter.
    pub fn run(&self, dataset: &Dataset, folder: &Path) -> Result<()> {
        fs::create_dir_all(folder)?;
        let settings = serde_json::json!({
            "settings": self.settings,
            "model": self.embedder.map(|embedder| embedder.model),
            "reranked": self.reranker.map(|_| Reranker::DEPTH),
            "min_similarity": self.min_similarity,
        });
        let budget = Some(Query::DEFAULT_BUDGET);
        let mut output = Output::create(folder, dataset, self.label, settings, budget)?;
        for instance in &dataset.instances {
            let directory = tempfile::tempdir()?;
            let path = directory.path().join("memory.db");
            let start = Instant::now();
            let (memory, store) = Memory::create(path, instance, &self.settings.tuning)?;
            if let Some(embedder) = self.embedder {
                embedder.embed_store(&store)?;
            }
            output.ingest(instance, milliseconds(start), store.stats()?.file_bytes)?;
            for question in &instance.questions {
                let mut query = Query::new(question.text.as_str())
                    .now(question.time)
                    .per_source(self.settings.per_source)
                    .fusion(self.settings.fusion());
                query.min_similarity = self.min_similarity;
                let start = Instant::now();
                if let Some(embedder) = self.embedder {
                    query.vector = Some(embedder.embed(&question.text)?);
                }
                let search = |query: Query| match self.reranker {
                    Some(reranker) => store.search_reranked(query, reranker, Reranker::DEPTH),
                    None => store.search(query),
                };
                let default = search(query.clone())?.len();
                let elapsed = milliseconds(start);
                let context =
                    store.render(search(query.clone().for_context())?, &Rendering::default())?;
                let hits = search(query.limit(DEPTH).no_budget())?
                    .into_iter()
                    .filter_map(|hit| Some(whole(memory.turn(&hit.reference)?, hit.text)))
                    .collect();
                output.query(question, elapsed, hits, default, Some(context.text))?;
            }
        }
        output.writer.flush()?;
        Ok(())
    }
}

/// Runs the baseline like any other system.
pub fn run_baseline(dataset: &Dataset, folder: &Path) -> Result<()> {
    let mut output = Output::create(folder, dataset, "fts5", serde_json::Value::Null, None)?;
    for instance in &dataset.instances {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("log.db");
        let start = Instant::now();
        let mut baseline = Baseline::open(&path)?;
        baseline.add_instance(instance)?;
        output.ingest(
            instance,
            milliseconds(start),
            crate::speed::files_size(&path)?,
        )?;
        for question in &instance.questions {
            let start = Instant::now();
            baseline.search(&question.text, Query::DEFAULT_LIMIT, None)?;
            let elapsed = milliseconds(start);
            let hits = baseline
                .search(&question.text, DEPTH, None)?
                .iter()
                .filter_map(|ranked| {
                    let turn = ranked.turn?;
                    let text = &instance.sessions[turn.session].turns[turn.turn].text;
                    Some(whole(turn, text.clone()))
                })
                .collect();
            output.query(question, elapsed, hits, Query::DEFAULT_LIMIT, None)?;
        }
    }
    output.writer.flush()?;
    Ok(())
}

fn whole(turn: TurnId, text: String) -> Hit {
    let chars = text.chars().count();
    Hit {
        chars,
        spans: vec![Span {
            session: turn.session,
            turn: turn.turn,
            start: 0,
            chars,
        }],
        text: Some(text),
    }
}

struct Output {
    writer: BufWriter<fs::File>,
}

impl Output {
    fn create(
        folder: &Path,
        dataset: &Dataset,
        name: &str,
        settings: serde_json::Value,
        default_budget: Option<usize>,
    ) -> Result<Self> {
        let path = folder.join(format!("{}.{name}.jsonl", dataset.name));
        let mut output = Self {
            writer: BufWriter::new(fs::File::create(path)?),
        };
        output.line(&Line::System {
            name: name.to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            settings,
            default_budget,
        })?;
        Ok(output)
    }

    fn ingest(&mut self, instance: &Instance, ms: f64, bytes: u64) -> Result<()> {
        self.line(&Line::Ingest {
            instance: instance.id.clone(),
            ms,
            bytes,
            failed: 0,
        })
    }

    fn query(
        &mut self,
        question: &Question,
        ms: f64,
        hits: Vec<Hit>,
        default_hits: usize,
        context: Option<String>,
    ) -> Result<()> {
        self.line(&Line::Query {
            question: question.id.clone(),
            ms,
            hits,
            default_hits,
            context,
        })
    }

    fn line(&mut self, line: &Line) -> Result<()> {
        serde_json::to_writer(&mut self.writer, line)?;
        writeln!(self.writer)?;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Comparison {
    pub dataset: String,
    pub systems: Vec<SystemSummary>,
}

#[derive(Serialize)]
pub struct SystemSummary {
    pub label: String,
    pub name: String,
    pub version: String,
    pub settings: serde_json::Value,
    pub questions: usize,
    pub ingest_ms_p50: f64,
    pub ingest_ms_total: f64,
    pub megabytes_total: f64,
    pub failed_turns: usize,
    pub query_ms_mean: f64,
    pub query_ms_p50: f64,
    pub query_ms_p95: f64,
    pub groups: Vec<ScoredGroup>,
}

#[derive(Serialize)]
pub struct ScoredGroup {
    pub split: Split,
    pub kind: String,
    pub questions: usize,
    pub means: Metrics,
    /// By metric: mean, low and high of the paired difference to the first system.
    pub differences: BTreeMap<String, [f64; 3]>,
}

struct Scored {
    summary: SystemSummary,
    by_question: HashMap<String, Metrics>,
}

/// Scores result files; the first one is what the others are compared with.
///
/// Questions that are not in the dataset are skipped, so that one half can be scored alone.
pub fn score(dataset: &Dataset, files: &[PathBuf], output: Option<&Path>) -> Result<()> {
    let questions: HashMap<&str, &Question> = dataset
        .instances
        .iter()
        .flat_map(|instance| &instance.questions)
        .map(|question| (question.id.as_str(), question))
        .collect();
    let owner: HashMap<&str, &Instance> = dataset
        .instances
        .iter()
        .flat_map(|instance| {
            let ids = instance
                .questions
                .iter()
                .map(|question| question.id.as_str());
            ids.map(move |id| (id, instance))
        })
        .collect();
    let mut scored: Vec<Scored> = files
        .iter()
        .map(|file| read(file, &questions, &owner))
        .collect::<Result<_>>()?;
    let reference: HashMap<String, Metrics> = scored
        .first()
        .context("no result files")?
        .by_question
        .clone();
    for system in &mut scored {
        system.summary.groups = groups(&system.by_question, &questions, &reference);
    }
    let comparison = Comparison {
        dataset: dataset.name.to_owned(),
        systems: scored.into_iter().map(|scored| scored.summary).collect(),
    };
    if let Some(path) = output {
        write_json(path, &comparison)?;
    }
    print!("{}", crate::report::comparison(&comparison));
    Ok(())
}

fn read(
    file: &Path,
    questions: &HashMap<&str, &Question>,
    owner: &HashMap<&str, &Instance>,
) -> Result<Scored> {
    let reader = BufReader::new(
        fs::File::open(file).with_context(|| format!("reading {}", file.display()))?,
    );
    let (mut ingest, mut query) = (Vec::new(), Vec::new());
    let (mut bytes, mut failed_turns) = (0, 0);
    let mut system = None;
    let mut default_budget = usize::MAX;
    let mut by_question = HashMap::new();
    for line in reader.lines() {
        match serde_json::from_str(&line?).with_context(|| file.display().to_string())? {
            Line::System {
                name,
                version,
                settings,
                default_budget: budget,
            } => {
                default_budget = budget.unwrap_or(usize::MAX);
                system = Some((name, version, settings));
            }
            Line::Done { .. } => {}
            Line::Ingest {
                ms,
                bytes: size,
                failed,
                ..
            } => {
                ingest.push(ms);
                bytes += size;
                failed_turns += failed;
            }
            Line::Query {
                question: id,
                ms,
                hits,
                default_hits,
                ..
            } => {
                let Some(question) = questions.get(id.as_str()) else {
                    continue;
                };
                query.push(ms);
                let instance = owner[id.as_str()];
                let metrics = measure(question, instance, &hits, (default_hits, default_budget));
                ensure!(
                    by_question.insert(id.clone(), metrics).is_none(),
                    "{id} is answered twice"
                );
            }
        }
    }
    let (name, version, settings) =
        system.with_context(|| format!("{} does not say what ran", file.display()))?;
    ingest.sort_by(f64::total_cmp);
    query.sort_by(f64::total_cmp);
    let label = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.split_once('.'))
        .map_or(name.as_str(), |(_, label)| label)
        .to_owned();
    Ok(Scored {
        summary: SystemSummary {
            label,
            name,
            version,
            settings,
            questions: by_question.len(),
            ingest_ms_p50: percentile(&ingest, 0.5),
            ingest_ms_total: ingest.iter().sum(),
            megabytes_total: bytes as f64 / 1e6,
            failed_turns,
            query_ms_mean: query.iter().sum::<f64>() / query.len().max(1) as f64,
            query_ms_p50: percentile(&query, 0.5),
            query_ms_p95: percentile(&query, 0.95),
            groups: Vec::new(),
        },
        by_question,
    })
}

fn measure(
    question: &Question,
    instance: &Instance,
    hits: &[Hit],
    (default_hits, default_budget): (usize, usize),
) -> Metrics {
    let mut metrics = ranking(question, &turns(hits, instance, usize::MAX));
    for (name, budget, hits) in [
        ("filled", BUDGET, hits),
        (
            "default",
            default_budget,
            &hits[..default_hits.min(hits.len())],
        ),
    ] {
        let returned = turns(hits, instance, budget);
        let chars: usize = hits.iter().map(|hit| hit.chars).sum();
        metrics.insert(format!("{name}.chars"), chars.min(budget) as f64);
        if !question.gold_turns.is_empty() {
            let found = question
                .gold_turns
                .iter()
                .filter(|gold| returned.iter().any(|ranked| ranked.turn == Some(**gold)))
                .count();
            metrics.insert(
                format!("{name}.turn.share"),
                found as f64 / question.gold_turns.len() as f64,
            );
        }
    }
    metrics
}

/// The turns in the first `budget` characters of the hits. A hit with several turns gives a rank to each, in the order of
/// its text. A turn in pieces counts once the pieces together are enough.
fn turns(hits: &[Hit], instance: &Instance, budget: usize) -> Vec<Ranked> {
    let mut remaining = budget;
    let mut collected: HashMap<TurnId, usize> = HashMap::new();
    let mut ranked = Vec::new();
    for hit in hits {
        let before = ranked.len();
        for span in &hit.spans {
            let id = TurnId {
                session: span.session,
                turn: span.turn,
            };
            let visible = span.chars.min(remaining.saturating_sub(span.start));
            let Some(turn) = instance
                .sessions
                .get(id.session)
                .and_then(|session| session.turns.get(id.turn))
            else {
                continue;
            };
            let length = turn.text.trim().chars().count();
            let sum = collected.entry(id).or_default();
            let was_enough = is_enough(*sum, length);
            *sum += visible;
            if visible > 0 && !was_enough && is_enough(*sum, length) {
                ranked.push(Ranked {
                    turn: Some(id),
                    chars: visible,
                });
            }
        }
        // A hit that is no turn still takes up a rank.
        if ranked.len() == before && hit.spans.is_empty() {
            ranked.push(Ranked {
                turn: None,
                chars: hit.chars,
            });
        }
        remaining = remaining.saturating_sub(hit.chars);
        if remaining == 0 {
            break;
        }
    }
    ranked
}

fn is_enough(chars: usize, length: usize) -> bool {
    chars > 0 && chars >= ENOUGH_CHARS.min(length.div_ceil(2))
}

fn groups(
    by_question: &HashMap<String, Metrics>,
    questions: &HashMap<&str, &Question>,
    reference: &HashMap<String, Metrics>,
) -> Vec<ScoredGroup> {
    let mut groups: BTreeMap<(Split, &str), Vec<&str>> = BTreeMap::new();
    for id in by_question.keys() {
        let question = questions[id.as_str()];
        let split = Split::of(id);
        groups.entry((split, &question.kind)).or_default().push(id);
        if question.answerable {
            groups.entry((split, ANSWERABLE)).or_default().push(id);
        }
    }
    groups
        .into_iter()
        .map(|((split, kind), mut ids)| {
            ids.sort_unstable();
            let means = means(ids.iter().map(|id| &by_question[*id]));
            let differences = means
                .keys()
                .map(|metric| {
                    let paired: Vec<f64> = ids
                        .iter()
                        .filter_map(|id| {
                            let own = by_question[*id].get(metric)?;
                            Some(own - reference.get(*id)?.get(metric)?)
                        })
                        .collect();
                    (metric.clone(), paired_difference(&paired))
                })
                .collect();
            ScoredGroup {
                split,
                kind: kind.to_owned(),
                questions: ids.len(),
                means,
                differences,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locomo;

    fn instance() -> Instance {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/locomo.json");
        locomo::load(&sample).unwrap().instances.remove(0)
    }

    fn span(session: usize, turn: usize, start: usize, chars: usize) -> Span {
        Span {
            session,
            turn,
            start,
            chars,
        }
    }

    fn hit(chars: usize, spans: Vec<Span>) -> Hit {
        Hit {
            chars,
            spans,
            text: None,
        }
    }

    fn ids(ranked: &[Ranked]) -> Vec<Option<(usize, usize)>> {
        let id = |ranked: &Ranked| ranked.turn.map(|turn| (turn.session, turn.turn));
        ranked.iter().map(id).collect()
    }

    #[test]
    fn a_chunk_gives_a_rank_to_each_of_its_turns() {
        // The turns have 32, 37, 16 and 38 characters.
        let hits = [
            hit(80, vec![span(0, 0, 0, 32), span(0, 1, 33, 37)]),
            hit(5, vec![]),
            // Less than half of the turn, and then the rest of it.
            hit(10, vec![span(1, 1, 0, 10)]),
            hit(28, vec![span(1, 1, 0, 28)]),
        ];
        let ranked = turns(&hits, &instance(), usize::MAX);
        assert_eq!(
            ids(&ranked),
            [Some((0, 0)), Some((0, 1)), None, Some((1, 1))]
        );
    }

    #[test]
    fn the_budget_cuts_through_a_chunk() {
        let hits = [hit(80, vec![span(0, 0, 0, 32), span(0, 1, 33, 37)])];
        let cut = |budget| ids(&turns(&hits, &instance(), budget));
        assert_eq!(cut(80), [Some((0, 0)), Some((0, 1))]);
        assert_eq!(cut(40), [Some((0, 0))]);
        assert_eq!(cut(10), []);
    }
}
