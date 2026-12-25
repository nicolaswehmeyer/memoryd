//! Speed and size on generated text.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use memoryd::{
    Channels, Document, Filter, Hint, Mode, Options, Origin, PassageVector, PendingHint, Query,
    Store, Timestamp, Turn,
};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::baseline::Baseline;
use crate::data::TurnId;
use crate::embed::Reranker;
use crate::metrics::{Random, percentile};
use crate::provenance::Provenance;
use crate::run::{milliseconds, write_json};

const VOCABULARY: usize = 50_000;
const PARAGRAPHS_PER_DOCUMENT: usize = 10;
const WORDS_PER_PARAGRAPH: usize = 110;
const SHORT_QUERY_WORDS: usize = 3;
const LONG_QUERY_WORDS: usize = 20;
const QUERIES: usize = 200;
/// Documents of one transaction when they are stored in batches.
const BATCH: usize = 100;
/// A reranker takes a hundred times as long as the search.
const RERANKED_QUERIES: usize = 50;
const DIMENSION: usize = 384;
const COMMON_QUERY_WORDS: usize = 5;
/// The most frequent words. The rarest of them is in about one passage of forty.
const COMMON_WORDS: usize = 400;
const HINT_WORDS: usize = 10;
/// Every hint writes the index entry of its passage again, which takes a while for a million of them.
const HINTED_PASSAGES: usize = 20_000;
const VECTOR_BATCH: usize = 4096;

#[derive(Serialize, Deserialize)]
pub struct Speed {
    pub provenance: Provenance,
    pub sizes: Vec<Measured>,
}

#[derive(Serialize, Deserialize)]
pub struct Measured {
    pub passages: u64,
    pub text_mib: f64,
    pub memoryd: System,
    pub baseline: System,
    pub vector_store_seconds: f64,
    pub file_mib_with_vectors: f64,
    /// The first dense search reads all vectors into memory.
    pub first_dense_ms: f64,
    pub dense: Latency,
    /// Words and vectors together, the default with vectors.
    pub hybrid_short: Latency,
    pub hybrid_long: Latency,
    /// The same short queries with a reranker behind them, if there is one.
    pub reranked_short: Option<Latency>,
    /// The same text as turns of conversations, where a search also looks at the turns beside a hit.
    pub turns_short: Latency,
    pub turns_long: Latency,
    /// Seconds to store them, a transaction for each conversation.
    pub turns_ingest_seconds: f64,
    /// Five words that are each among the most frequent ones. Results from before version 0.2 have neither this nor what
    /// follows.
    #[serde(default)]
    pub common: Option<Latency>,
    #[serde(default)]
    pub typeahead: Option<Typeahead>,
    #[serde(default)]
    pub hints: Option<Hints>,
}

/// Ten words of hints for each of some passages.
#[derive(Serialize, Deserialize)]
pub struct Hints {
    pub passages: usize,
    pub seconds: f64,
    /// What they add to the file.
    pub adds_mib: f64,
}

/// The index for search while somebody types.
#[derive(Serialize, Deserialize)]
pub struct Typeahead {
    pub build_seconds: f64,
    /// What it adds to the file.
    pub adds_mib: f64,
    /// The first two, three and four letters of a word.
    pub starts: Latency,
    /// A whole word and the start of another one.
    pub two_words: Latency,
    /// The same with a single letter in front.
    #[serde(default)]
    pub letter_first: Option<Latency>,
    /// Like [`System::batch_ingest_seconds`] and [`Measured::turns_ingest_seconds`], in a store that has the index.
    #[serde(default)]
    pub batch_ingest_seconds: Option<f64>,
    #[serde(default)]
    pub turns_ingest_seconds: Option<f64>,
}

#[derive(Serialize, Deserialize)]
pub struct System {
    /// Seconds with a transaction for each document, and with one for [`BATCH`] documents.
    pub ingest_seconds: f64,
    pub batch_ingest_seconds: f64,
    pub file_mib: f64,
    pub short: Latency,
    pub long: Latency,
}

/// Milliseconds.
#[derive(Serialize, Deserialize)]
pub struct Latency {
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

pub fn run(sizes: &[u64], reranker: Option<&Reranker>, output: &Path) -> Result<PathBuf> {
    let provenance = Provenance::collect()?;
    let folder = output.join(provenance.folder());
    let sizes = sizes
        .iter()
        .map(|&passages| measure(passages, reranker))
        .collect::<Result<_>>()?;
    fs::create_dir_all(&folder)?;
    write_json(&folder.join("speed.json"), &Speed { provenance, sizes })?;
    Ok(folder)
}

/// The paragraphs of one document.
fn paragraphs(words: &Words, random: &mut Random) -> Vec<String> {
    (0..PARAGRAPHS_PER_DOCUMENT)
        .map(|_| words.text(random, WORDS_PER_PARAGRAPH))
        .collect()
}

struct Filled {
    store: Store,
    baseline: Baseline,
    passages: u64,
    bytes: usize,
    library_seconds: f64,
    baseline_seconds: f64,
}

/// Fills a store and the baseline with the same text, `batch` documents in each transaction.
fn fill(
    directory: &Path,
    words: &Words,
    passages: u64,
    batch: usize,
    typeahead: bool,
) -> Result<Filled> {
    let mut filled = Filled {
        store: Store::open(directory.join("memory.db"), Options::default())?,
        baseline: Baseline::open(&directory.join("log.db"))?,
        passages: 0,
        bytes: 0,
        library_seconds: 0.0,
        baseline_seconds: 0.0,
    };
    filled.store.set_typeahead(typeahead)?;
    let mut random = Random::new(7);
    let mut number = 0;
    while filled.passages < passages {
        let paragraphs: Vec<Vec<String>> =
            (0..batch).map(|_| paragraphs(words, &mut random)).collect();
        let documents: Vec<Document> = (number..)
            .zip(&paragraphs)
            .map(|(number, text)| Document::new(format!("document-{number}"), text.join("\n\n")))
            .collect();
        filled.bytes += documents
            .iter()
            .map(|document| document.text.len())
            .sum::<usize>();
        let start = Instant::now();
        let stored = filled.store.put_documents(&documents)?;
        filled.library_seconds += start.elapsed().as_secs_f64();
        filled.passages += stored.iter().map(|stored| stored.added as u64).sum::<u64>();
        let start = Instant::now();
        let turns = (number..).zip(&paragraphs).flat_map(|(session, text)| {
            text.iter()
                .enumerate()
                .map(move |(turn, text)| (TurnId { session, turn }, text.as_str()))
        });
        filled.baseline.add(turns)?;
        filled.baseline_seconds += start.elapsed().as_secs_f64();
        number += batch;
    }
    Ok(filled)
}

/// The text as conversations of ten turns, two people taking turns, one conversation a minute.
///
/// Also returns the seconds storing it took.
fn as_turns(words: &Words, passages: u64, typeahead: bool) -> Result<(TempDir, Store, f64)> {
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path().join("turns.db"), Options::default())?;
    store.set_typeahead(typeahead)?;
    let mut random = Random::new(7);
    let mut seconds = 0.0;
    for number in 0..passages.div_ceil(PARAGRAPHS_PER_DOCUMENT as u64) {
        let time = Timestamp::from_millis(1_700_000_000_000 + number as i64 * 60_000)?;
        let turns: Vec<Turn> = paragraphs(words, &mut random)
            .into_iter()
            .enumerate()
            .map(|(index, text)| {
                let author = if index % 2 == 0 { "Ines" } else { "Tomasz" };
                Turn::new("user", text).author(author).time(time)
            })
            .collect();
        let start = Instant::now();
        store.put_turns(format!("conversation-{number}"), &turns)?;
        seconds += start.elapsed().as_secs_f64();
    }
    Ok((directory, store, seconds))
}

fn measure(passages: u64, reranker: Option<&Reranker>) -> Result<Measured> {
    eprintln!("{passages} passages");
    let words = Words::new();
    let (library_batched, baseline_batched) = {
        let directory = tempfile::tempdir()?;
        let filled = fill(directory.path(), &words, passages, BATCH, false)?;
        (filled.library_seconds, filled.baseline_seconds)
    };
    let directory = tempfile::tempdir()?;
    let Filled {
        store,
        baseline,
        passages: stored,
        bytes,
        library_seconds,
        baseline_seconds,
    } = fill(directory.path(), &words, passages, 1, false)?;
    let mut random = Random::new(8);
    let short = words.queries(SHORT_QUERY_WORDS);
    let long = words.queries(LONG_QUERY_WORDS);
    let lexical = |text: &String| -> Result<()> {
        store.search(Query::new(text.as_str()))?;
        Ok(())
    };
    let log = |text: &String| -> Result<()> {
        let defaults = Query::default();
        baseline.search(text, Query::DEFAULT_LIMIT, defaults.budget)?;
        Ok(())
    };
    let library = System {
        ingest_seconds: library_seconds,
        batch_ingest_seconds: library_batched,
        file_mib: mib(store.stats()?.file_bytes),
        short: latency(&short, lexical)?,
        long: latency(&long, lexical)?,
    };
    let baseline = System {
        ingest_seconds: baseline_seconds,
        batch_ingest_seconds: baseline_batched,
        file_mib: mib(files_size(&directory.path().join("log.db"))?),
        short: latency(&short, log)?,
        long: latency(&long, log)?,
    };

    let common = latency(&words.common_queries(), lexical)?;

    let start = Instant::now();
    loop {
        let pending = store.pending_vectors(VECTOR_BATCH)?;
        if pending.is_empty() {
            break;
        }
        let vectors: Vec<PassageVector> = pending
            .into_iter()
            .map(|passage| PassageVector {
                reference: passage.reference,
                part: passage.part,
                vector: vector(&mut random),
            })
            .collect();
        store.put_vectors("random", &vectors)?;
    }
    let vector_store_seconds = start.elapsed().as_secs_f64();
    let queries: Vec<Query> = (0..=QUERIES)
        .map(|_| Query {
            channels: Channels {
                dense: true,
                ..Channels::NONE
            },
            // Random vectors are not similar; the gate would let nothing through to be loaded.
            min_similarity: Some(-1.0),
            ..Query::new("").vector(vector(&mut random))
        })
        .collect();
    let search = |query: &Query| -> Result<()> {
        store.search(query.clone())?;
        Ok(())
    };
    let start = Instant::now();
    search(&queries[0])?;
    let first_dense_ms = milliseconds(start);
    let mut both = |texts: &[String]| -> Result<Latency> {
        let queries: Vec<Query> = texts
            .iter()
            .map(|text| Query::new(text.as_str()).vector(vector(&mut random)))
            .collect();
        latency(&queries, search)
    };
    let (hybrid_short, hybrid_long) = (both(&short)?, both(&long)?);
    let reranked = |reranker: &Reranker| -> Result<Latency> {
        let queries: Vec<Query> = short
            .iter()
            .take(RERANKED_QUERIES)
            .map(|text| Query::new(text.as_str()).vector(vector(&mut random)))
            .collect();
        latency(&queries, |query| {
            store.search_reranked(query.clone(), reranker, Reranker::DEPTH)?;
            Ok(())
        })
    };
    let reranked_short = reranker.map(reranked).transpose()?;
    let turns = as_turns(&words, passages, false)?;
    let by_turn = |text: &String| -> Result<()> {
        turns.1.search(Query::new(text.as_str()))?;
        Ok(())
    };
    let (turns_short, turns_long) = (latency(&short, by_turn)?, latency(&long, by_turn)?);
    let file_mib_with_vectors = mib(store.stats()?.file_bytes);
    // Last, because they leave free pages behind.
    let typeahead = typeahead(&store, &words, passages)?;
    let hints = hints(&store, &words)?;
    Ok(Measured {
        passages: stored,
        text_mib: bytes as f64 / f64::from(1 << 20),
        memoryd: library,
        baseline,
        vector_store_seconds,
        file_mib_with_vectors,
        first_dense_ms,
        hybrid_short,
        hybrid_long,
        reranked_short,
        turns_short,
        turns_long,
        turns_ingest_seconds: turns.2,
        common: Some(common),
        typeahead: Some(typeahead),
        hints: Some(hints),
        dense: latency(&queries[1..], search)?,
    })
}

/// Builds the index, measures it and removes it again.
fn typeahead(store: &Store, words: &Words, passages: u64) -> Result<Typeahead> {
    let before = compact_mib(store)?;
    let start = Instant::now();
    store.set_typeahead(true)?;
    let build_seconds = start.elapsed().as_secs_f64();
    let adds_mib = compact_mib(store)? - before;
    let search = |text: &String| -> Result<()> {
        store.search(Query::new(text.as_str()).mode(Mode::Typeahead).limit(20))?;
        Ok(())
    };
    let typed: Vec<String> = words.queries(1);
    let cut = |(index, word): (usize, &String)| word.chars().take(2 + index % 3).collect();
    let starts: Vec<String> = typed.iter().enumerate().map(cut).collect();
    let next = starts.iter().cycle().skip(1);
    let two: Vec<String> = typed
        .iter()
        .zip(next)
        .map(|(word, start)| format!("{word} {start}"))
        .collect();
    let letters: Vec<String> = two
        .iter()
        .map(|two| format!("{} {two}", two.chars().next().unwrap_or('a')))
        .collect();
    let batch_ingest_seconds = {
        let directory = tempfile::tempdir()?;
        fill(directory.path(), words, passages, BATCH, true)?.library_seconds
    };
    let measured = Typeahead {
        build_seconds,
        adds_mib,
        starts: latency(&starts, search)?,
        two_words: latency(&two, search)?,
        letter_first: Some(latency(&letters, search)?),
        batch_ingest_seconds: Some(batch_ingest_seconds),
        turns_ingest_seconds: Some(as_turns(words, passages, true)?.2),
    };
    store.set_typeahead(false)?;
    Ok(measured)
}

/// The size of a copy, which has no free pages.
fn compact_mib(store: &Store) -> Result<f64> {
    let directory = tempfile::tempdir()?;
    let copy = directory.path().join("copy.db");
    store.backup(&copy)?;
    Ok(mib(fs::metadata(&copy)?.len()))
}

/// Gives the first passages hints.
fn hints(store: &Store, words: &Words) -> Result<Hints> {
    let before = compact_mib(store)?;
    let mut random = Random::new(9);
    let pending = store.pending_hints(&Filter::default(), HINTED_PASSAGES)?;
    let mut seconds = 0.0;
    for batch in pending.chunks(BATCH) {
        let hint = |item: &PendingHint| {
            let target = Origin::Item(item.reference.clone());
            Hint::new(target, words.text(&mut random, HINT_WORDS))
        };
        let hints: Vec<Hint> = batch.iter().map(hint).collect();
        let start = Instant::now();
        store.put_hints(&hints)?;
        seconds += start.elapsed().as_secs_f64();
    }
    Ok(Hints {
        passages: pending.len(),
        seconds,
        adds_mib: compact_mib(store)? - before,
    })
}

pub fn latency<T>(queries: &[T], search: impl Fn(&T) -> Result<()>) -> Result<Latency> {
    let mut times = Vec::with_capacity(queries.len());
    for query in queries {
        let start = Instant::now();
        search(query)?;
        times.push(milliseconds(start));
    }
    times.sort_by(f64::total_cmp);
    Ok(Latency {
        p50: percentile(&times, 0.5),
        p95: percentile(&times, 0.95),
        p99: percentile(&times, 0.99),
    })
}

fn vector(random: &mut Random) -> Vec<f32> {
    (0..DIMENSION)
        .map(|_| (random.unit() * 2.0 - 1.0) as f32)
        .collect()
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

/// The database and its write-ahead log, which is what [`memoryd::Stats::file_bytes`] counts.
pub fn files_size(path: &Path) -> Result<u64> {
    let log = path.with_extension("db-wal");
    let log = fs::metadata(log).map_or(0, |metadata| metadata.len());
    Ok(fs::metadata(path)?.len() + log)
}

/// Invented words whose frequencies follow Zipf's law, as those of a language roughly do.
struct Words {
    words: Vec<String>,
    /// Running sums of the frequencies.
    cumulative: Vec<f64>,
}

impl Words {
    fn new() -> Self {
        let mut sum = 0.0;
        Self {
            words: (0..VOCABULARY).map(word).collect(),
            cumulative: (1..=VOCABULARY)
                .map(|rank| {
                    sum += 1.0 / rank as f64;
                    sum
                })
                .collect(),
        }
    }

    fn text(&self, random: &mut Random, count: usize) -> String {
        let total = self.cumulative.last().copied().unwrap_or(0.0);
        let words: Vec<&str> = (0..count)
            .map(|_| {
                let point = random.unit() * total;
                let index = self.cumulative.partition_point(|sum| *sum <= point);
                self.words[index.min(VOCABULARY - 1)].as_str()
            })
            .collect();
        words.join(" ")
    }

    fn common_queries(&self) -> Vec<String> {
        let mut random = Random::new(10);
        let mut word = || self.words[(random.unit() * COMMON_WORDS as f64) as usize].as_str();
        (0..QUERIES)
            .map(|_| {
                (0..COMMON_QUERY_WORDS)
                    .map(|_| word())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    fn queries(&self, count: usize) -> Vec<String> {
        let mut random = Random::new(count as u64);
        (0..QUERIES)
            .map(|_| self.text(&mut random, count))
            .collect()
    }
}

/// A distinct pronounceable word for every number: its digits written as syllables.
fn word(mut number: usize) -> String {
    const CONSONANTS: &[u8] = b"bdfgklmnprstvz";
    const VOWELS: &[u8] = b"aeiou";
    let mut word = String::new();
    loop {
        word.push(char::from(CONSONANTS[number % CONSONANTS.len()]));
        number /= CONSONANTS.len();
        word.push(char::from(VOWELS[number % VOWELS.len()]));
        number /= VOWELS.len();
        if number == 0 {
            // Without an ending the stemmer would take some of the vowels for one.
            word.push('x');
            return word;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn words_are_distinct() {
        let words: BTreeSet<String> = (0..VOCABULARY).map(word).collect();
        assert_eq!(words.len(), VOCABULARY);
    }

    #[test]
    fn a_small_measurement_is_complete() {
        let measured = measure(20, None).unwrap();
        assert!(measured.passages >= 20);
        assert!(measured.file_mib_with_vectors >= measured.memoryd.file_mib);
        assert!(measured.dense.p50 <= measured.dense.p99);
    }
}
