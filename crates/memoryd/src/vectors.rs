//! Vectors supplied by the caller and the exact search over them.

use std::collections::{HashMap, HashSet};
use std::num::NonZero;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};
use std::thread;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::{lock, meta};
use crate::error::Missing;
use crate::model::check_key;
use crate::search::{Scored, take_best};
use crate::sources::{self, Scope};
use crate::{Error, Reference, Result, SourceKind, hints};

/// Vectors per block. A block is the unit of work of a thread and of copying when vectors are added.
const BLOCK_VECTORS: usize = 4096;
/// Numbers to multiply below which one thread is faster than starting several.
const MIN_PARALLEL_VALUES: usize = 2_000_000;

/// The vector of one passage, from any embedding model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PassageVector {
    /// The passage or turn.
    pub reference: Reference,
    /// Which piece of a long turn; 0 for documents and short turns.
    #[serde(default)]
    pub part: u32,
    /// Only its direction is kept, because search uses the cosine. All zeros mean that the model has nothing to say
    /// about the passage: it is never found by similarity and no longer listed by
    /// [`pending_vectors`](crate::Store::pending_vectors).
    pub vector: Vec<f32>,
}

impl PassageVector {
    /// The vector of a passage or a short turn.
    pub fn new(reference: Reference, vector: Vec<f32>) -> Self {
        Self {
            reference,
            part: 0,
            vector,
        }
    }

    /// Sets [`part`](Self::part).
    pub fn part(mut self, part: u32) -> Self {
        self.part = part;
        self
    }
}

/// A passage without a vector, or with one that is out of date, with everything a caller may want to embed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PendingVector {
    /// The passage or turn.
    pub reference: Reference,
    /// Which piece of a long turn; 0 for documents and short turns.
    pub part: u32,
    /// Title of the source.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `; empty if there are none.
    pub heading: String,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The passage.
    pub text: String,
    /// The [hints](crate::Hint) of the source and of the item, if the store was opened with
    /// [`Options::embed_hints`](crate::Options::embed_hints) and there are any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hints: Option<String>,
}

impl PendingVector {
    /// The text to embed: the passage with what it does not say itself. A turn has its author in front, as in
    /// `Mira: I moved last week`, because questions name people and turns say "I". Any other passage has the title and
    /// the headings above it on a line of its own, without those that are in the passage itself. [`hints`](Self::hints)
    /// follow on a line of their own.
    ///
    /// Models that want an instruction in front of a passage get it before this text.
    pub fn text_to_embed(&self) -> String {
        let mut text = with_context(
            self.author.as_deref(),
            self.title.as_deref(),
            &self.heading,
            &self.text,
        );
        if let Some(hints) = &self.hints {
            text.push('\n');
            text.push_str(hints);
        }
        text
    }
}

/// The title and the headings above a passage, without those that stand in the passage itself. The first passage of a
/// section has its heading in the text, and the title is often the first heading.
pub(crate) fn names_above<'a>(
    title: Option<&'a str>,
    heading: &'a str,
    text: &str,
) -> Vec<&'a str> {
    let mut above: Vec<&str> = Vec::new();
    for name in title.into_iter().chain(heading.split(" > ")) {
        let is_said = text
            .lines()
            .any(|line| line.trim_matches(['#', ' ']) == name);
        if !name.is_empty() && !is_said && !above.contains(&name) {
            above.push(name);
        }
    }
    above
}

/// A passage as a model should see it, see [`PendingVector::text_to_embed`].
pub(crate) fn with_context(
    author: Option<&str>,
    title: Option<&str>,
    heading: &str,
    text: &str,
) -> String {
    let text = text.trim();
    if let Some(author) = author {
        return format!("{author}: {text}");
    }
    let above = names_above(title, heading, text);
    if above.is_empty() {
        return text.to_owned();
    }
    format!("{}\n{text}", above.join(" > "))
}

pub(crate) fn put(connection: &Connection, model: &str, vectors: &[PassageVector]) -> Result<()> {
    check_key("vector.model", model)?;
    let Some(first) = vectors.first() else {
        return Ok(());
    };
    if first.vector.is_empty() {
        return Err(Error::invalid("vector.vector", "must not be empty"));
    }
    match meta::get::<String>(connection, meta::VECTOR_MODEL)? {
        Some(stored) if stored != model => {
            return Err(Error::ModelMismatch {
                stored,
                given: model.to_owned(),
            });
        }
        Some(_) => {}
        None => {
            meta::set(connection, meta::VECTOR_MODEL, model)?;
            meta::set(
                connection,
                meta::VECTOR_DIMENSION,
                first.vector.len() as i64,
            )?;
        }
    }
    let dimension = dimension(connection)?.unwrap_or(first.vector.len());
    for entry in vectors {
        check_dimension(dimension, &entry.vector)?;
        check_numbers("vector.vector", &entry.vector)?;
        let blob = to_blob(&normalize(&entry.vector));
        let (source, n) = sources::resolve(connection, &entry.reference)?;
        let passage = piece(connection, source, n, entry.part)?.ok_or_else(|| {
            Error::NotFound(Missing::Part {
                reference: entry.reference.clone(),
                part: entry.part,
            })
        })?;
        let stored: Option<Vec<u8>> = connection
            .prepare_cached("SELECT embedding FROM vectors WHERE passage_id = ?1")?
            .query_row([passage], |row| row.get(0))
            .optional()?;
        connection
            .prepare_cached("DELETE FROM passages_without_vector WHERE passage_id = ?1")?
            .execute([passage])?;
        if stored.as_ref() == Some(&blob) {
            continue;
        }
        if stored.is_some() {
            connection
                .prepare_cached("DELETE FROM vectors WHERE passage_id = ?1")?
                .execute([passage])?;
        }
        connection
            .prepare_cached("INSERT INTO vectors (passage_id, embedding) VALUES (?1, ?2)")?
            .execute(params![passage, blob])?;
    }
    Ok(())
}

fn piece(connection: &Connection, source: i64, n: u32, part: u32) -> Result<Option<i64>> {
    Ok(connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1 AND n = ?2 AND part = ?3")?
        .query_row(params![source, n, part], |row| row.get(0))
        .optional()?)
}

/// Stores the vectors of texts that were handed out as pending, apart from those that have changed since or are gone.
/// Returns how many it stored.
pub(crate) fn put_embedded(
    connection: &Connection,
    model: &str,
    embedded: Vec<(PendingVector, Vec<f32>)>,
    with_hints: bool,
) -> Result<usize> {
    let mut vectors = Vec::with_capacity(embedded.len());
    for (passage, vector) in embedded {
        let now = match sources::resolve(connection, &passage.reference) {
            Ok((source, n)) => piece(connection, source, n, passage.part)?,
            Err(Error::NotFound(_)) => None,
            Err(error) => return Err(error),
        };
        let Some(now) = now else { continue };
        let now = describe(connection, now, with_hints)?;
        if now.text_to_embed() == passage.text_to_embed() {
            vectors.push(PassageVector::new(passage.reference, vector).part(passage.part));
        }
    }
    put(connection, model, &vectors)?;
    Ok(vectors.len())
}

/// Lists passages as pending because what is embedded of them has changed. They keep the vector they have until there is
/// another one.
pub(crate) fn ask_again(
    connection: &Connection,
    source_id: i64,
    items: RangeInclusive<u32>,
) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT OR IGNORE INTO passages_without_vector (passage_id) \
             SELECT id FROM passages WHERE source_id = ?1 AND n BETWEEN ?2 AND ?3",
        )?
        .execute(params![source_id, items.start(), items.end()])?;
    Ok(())
}

/// Removes every vector, which also allows another model.
pub(crate) fn clear(connection: &Connection) -> Result<usize> {
    let removed = connection.execute("DELETE FROM vectors", [])?;
    connection.execute(
        "INSERT OR IGNORE INTO passages_without_vector (passage_id) SELECT id FROM passages",
        [],
    )?;
    forget_model(connection)?;
    Ok(removed)
}

/// After passages were removed: a store whose last vector went with them can take vectors of any model.
pub(crate) fn forget_model_if_unused(connection: &Connection) -> Result<()> {
    if meta::get::<String>(connection, meta::VECTOR_MODEL)?.is_some()
        && !connection
            .prepare_cached("SELECT 1 FROM vectors")?
            .exists([])?
    {
        forget_model(connection)?;
    }
    Ok(())
}

/// The similarity from which a vector of the stored model alone is enough in a strict search.
pub(crate) fn min_similarity(connection: &Connection) -> Result<Option<f64>> {
    meta::get(connection, meta::VECTOR_MIN_SIMILARITY)
}

pub(crate) fn set_min_similarity(connection: &Connection, similarity: Option<f64>) -> Result<()> {
    if meta::get::<String>(connection, meta::VECTOR_MODEL)?.is_none() {
        return Err(Error::invalid("similarity", "the store has no vectors yet"));
    }
    match similarity {
        Some(similarity) if similarity.is_finite() => {
            meta::set(connection, meta::VECTOR_MIN_SIMILARITY, similarity)
        }
        Some(_) => Err(Error::invalid("similarity", "must be a finite number")),
        None => meta::remove(connection, meta::VECTOR_MIN_SIMILARITY),
    }
}

fn forget_model(connection: &Connection) -> Result<()> {
    meta::remove(connection, meta::VECTOR_MIN_SIMILARITY)?;
    meta::add(connection, meta::VECTOR_GENERATION, 1)?;
    meta::remove(connection, meta::VECTOR_MODEL)?;
    meta::remove(connection, meta::VECTOR_DIMENSION)
}

pub(crate) fn pending(
    connection: &Connection,
    limit: usize,
    with_hints: bool,
) -> Result<Vec<PendingVector>> {
    let passages: Vec<i64> = connection
        .prepare_cached(
            "SELECT passage_id FROM passages_without_vector ORDER BY passage_id LIMIT ?1",
        )?
        .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let passages = passages.into_iter();
    passages
        .map(|passage| describe(connection, passage, with_hints))
        .collect()
}

fn describe(connection: &Connection, passage: i64, with_hints: bool) -> Result<PendingVector> {
    let mut statement = connection.prepare_cached(
        "SELECT s.kind, s.name, p.n, p.part, s.title, p.heading, t.role, t.author, p.text, p.source_id \
         FROM passages p JOIN sources s ON s.id = p.source_id \
         LEFT JOIN turns t ON t.source_id = p.source_id AND t.n = p.n WHERE p.id = ?1",
    )?;
    let mut rows = statement.query([passage])?;
    let row = rows
        .next()?
        .ok_or_else(|| Error::corrupt("a passage has no source"))?;
    let kind = SourceKind::parse(&row.get::<_, String>(0)?)?;
    let (n, part) = (row.get(2)?, row.get(3)?);
    let hints = if with_hints {
        hints::of_passage(connection, row.get(9)?, n, part)?
    } else {
        None
    };
    Ok(PendingVector {
        reference: kind.item(&row.get::<_, String>(1)?, n),
        part,
        title: row.get(4)?,
        heading: row.get(5)?,
        role: row.get(6)?,
        author: row.get(7)?,
        text: row.get(8)?,
        hints,
    })
}

/// `None` while there are no vectors.
pub(crate) fn dimension(connection: &Connection) -> Result<Option<usize>> {
    let dimension: Option<i64> = meta::get(connection, meta::VECTOR_DIMENSION)?;
    match dimension {
        None => Ok(None),
        Some(dimension) => usize::try_from(dimension)
            .ok()
            .filter(|dimension| *dimension > 0)
            .map(Some)
            .ok_or_else(|| Error::corrupt("the dimension of the vectors is not a positive number")),
    }
}

fn check_dimension(expected: usize, vector: &[f32]) -> Result<()> {
    if vector.len() != expected {
        return Err(Error::DimensionMismatch {
            expected,
            given: vector.len(),
        });
    }
    Ok(())
}

fn square(vector: &[f32]) -> f64 {
    vector.iter().map(|x| f64::from(*x) * f64::from(*x)).sum()
}

fn check_numbers(field: &'static str, vector: &[f32]) -> Result<()> {
    if vector.iter().any(|x| !x.is_finite()) {
        return Err(Error::invalid(field, "must consist of finite numbers"));
    }
    Ok(())
}

/// Checks the vector of a query, which needs a direction to compare with.
pub(crate) fn check_query(vector: &[f32]) -> Result<()> {
    check_numbers("query.vector", vector)?;
    if vector.iter().all(|x| *x == 0.0) {
        return Err(Error::invalid(
            "query.vector",
            "must not be empty or all zeros",
        ));
    }
    Ok(())
}

/// Brings a vector to unit length; all zeros stay what they are.
fn normalize(vector: &[f32]) -> Vec<f32> {
    let square = square(vector);
    // An exported vector must come back bit for bit, so what already has unit length is left alone.
    if square == 0.0 || (square - 1.0).abs() < 1e-6 {
        return vector.to_vec();
    }
    let length = square.sqrt();
    vector
        .iter()
        .map(|x| (f64::from(*x) / length) as f32)
        .collect()
}

pub(crate) fn to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub(crate) fn from_blob(blob: &[u8]) -> impl Iterator<Item = f32> {
    let (values, _) = blob.as_chunks::<4>();
    values.iter().map(|bytes| f32::from_le_bytes(*bytes))
}

/// The mean of what was compared, which can be added up over several stores.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mean {
    sum: f64,
    count: usize,
}

impl Mean {
    pub(crate) fn value(self) -> f64 {
        self.sum / self.count.max(1) as f64
    }
}

impl std::ops::AddAssign for Mean {
    fn add_assign(&mut self, other: Self) {
        self.sum += other.sum;
        self.count += other.count;
    }
}

/// Finds the passages whose vectors point in the direction of a query. The exact scan is the only implementation; an
/// approximate index can take its place here.
pub(crate) trait VectorSearch {
    /// Passages that `scope` lets through with their cosine similarity, best first, until `accept` has taken `limit`, and
    /// the mean similarity of all that `scope` lets through.
    fn nearest(
        &self,
        query: &[f32],
        limit: usize,
        scope: &Scope,
        accept: &mut dyn FnMut(&Scored) -> Result<bool>,
    ) -> Result<(Vec<Scored>, Mean)>;
}

/// Every vector of the store in memory. Reading them from the file for each query would cost more than comparing them.
#[derive(Clone, Default)]
struct Matrix {
    dimension: usize,
    /// State of the store this was read from.
    generation: i64,
    removals: i64,
    last_seq: i64,
    blocks: Vec<Arc<Block>>,
}

#[derive(Clone, Default)]
struct Block {
    passages: Vec<i64>,
    sources: Vec<i64>,
    /// `dimension` values per passage, one after the other.
    values: Vec<f32>,
}

/// In place of the passage whose vector was replaced by one without a direction. No row has this id.
const NO_PASSAGE: i64 = -1;

/// Keeps the matrix between queries and reads only what other calls and processes have added since.
#[derive(Default)]
pub(crate) struct VectorCache {
    current: Mutex<Arc<Matrix>>,
    /// Where the vector of each passage is in the current matrix. Held while the matrix is brought up to date; searches that can use the current one do not wait for it.
    slots: Mutex<HashMap<i64, usize>>,
}

impl VectorCache {
    pub(crate) fn clear(&self) {
        *lock(&self.current) = Arc::default();
        lock(&self.slots).clear();
    }

    /// The search over the current vectors; `None` when the store has none.
    pub(crate) fn current(&self, connection: &Connection) -> Result<Option<Arc<dyn VectorSearch>>> {
        let Some(dimension) = dimension(connection)? else {
            return Ok(None);
        };
        let state = Matrix {
            dimension,
            generation: meta::count(connection, meta::VECTOR_GENERATION)?,
            removals: meta::count(connection, meta::VECTOR_REMOVALS)?,
            last_seq: connection
                .prepare_cached("SELECT coalesce(max(seq), 0) FROM vectors")?
                .query_row([], |row| row.get(0))?,
            blocks: Vec::new(),
        };
        let cached = lock(&self.current).clone();
        if cached.serves(&state) {
            return Ok(Some(cached));
        }

        let mut slots = lock(&self.slots);
        // Another search may have done the work while this one waited.
        let cached = lock(&self.current).clone();
        if cached.serves(&state) {
            return Ok(Some(cached));
        }
        if cached.generation > state.generation {
            // This snapshot is from before the vectors were given up. Nobody else needs what it sees.
            let mut matrix = Matrix::empty_like(&state);
            matrix.load(connection, &mut HashMap::new())?;
            return Ok(Some(Arc::new(matrix)));
        }
        let mut matrix = if cached.generation == state.generation && cached.dimension == dimension {
            Matrix::clone(&cached)
        } else {
            slots.clear();
            Matrix::empty_like(&state)
        };
        if matrix.has_many_removed(&state) {
            matrix.compact(connection, &mut slots)?;
        }
        matrix.load(connection, &mut slots)?;
        let matrix = Arc::new(matrix);
        *lock(&self.current) = Arc::clone(&matrix);
        Ok(Some(matrix))
    }
}

impl Matrix {
    fn empty_like(state: &Self) -> Self {
        Self {
            last_seq: 0,
            blocks: Vec::new(),
            ..state.clone()
        }
    }

    /// Whether this matrix has every vector of a store in the given state. It may have more: the caller skips passages
    /// that do not exist, and the id of a passage is never used again.
    fn serves(&self, state: &Self) -> bool {
        self.generation == state.generation
            && self.dimension == state.dimension
            && self.last_seq >= state.last_seq
            && !self.has_many_removed(state)
    }

    fn len(&self) -> usize {
        self.blocks.iter().map(|block| block.passages.len()).sum()
    }

    /// Whether more than a quarter of the memory holds vectors of passages that are gone.
    fn has_many_removed(&self, state: &Self) -> bool {
        let removed = usize::try_from(state.removals - self.removals).unwrap_or(0);
        removed > self.len() / 4
    }

    /// Lets go of vectors whose passages are gone, without reading the others again.
    fn compact(&mut self, connection: &Connection, slots: &mut HashMap<i64, usize>) -> Result<()> {
        let live: HashSet<i64> = connection
            .prepare_cached("SELECT passage_id FROM vectors")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        self.removals = meta::count(connection, meta::VECTOR_REMOVALS)?;
        slots.clear();
        for block in std::mem::take(&mut self.blocks) {
            let vectors = block.values.chunks_exact(self.dimension);
            for ((passage, source), vector) in
                block.passages.iter().zip(&block.sources).zip(vectors)
            {
                if live.contains(passage) {
                    self.push(*passage, *source, vector.iter().copied(), slots);
                }
            }
        }
        Ok(())
    }

    fn push(
        &mut self,
        passage: i64,
        source: i64,
        vector: impl Iterator<Item = f32>,
        slots: &mut HashMap<i64, usize>,
    ) {
        let is_full = |block: &Arc<Block>| block.passages.len() == BLOCK_VECTORS;
        if self.blocks.last().is_none_or(is_full) {
            self.blocks.push(Arc::default());
        }
        if let Some(block) = self.blocks.last_mut().map(Arc::make_mut) {
            block.passages.push(passage);
            block.sources.push(source);
            block.values.extend(vector);
            slots.insert(passage, self.len() - 1);
        }
    }

    /// Adds what was stored after `last_seq`. A vector that was replaced has a new number, so it is among them and goes
    /// where the old one was.
    fn load(&mut self, connection: &Connection, slots: &mut HashMap<i64, usize>) -> Result<()> {
        let mut statement = connection.prepare_cached(
            "SELECT v.seq, v.passage_id, p.source_id, v.embedding \
             FROM vectors v JOIN passages p ON p.id = v.passage_id WHERE v.seq > ?1 ORDER BY v.seq",
        )?;
        let mut rows = statement.query([self.last_seq])?;
        while let Some(row) = rows.next()? {
            let blob = row.get_ref(3)?.as_blob().map_err(rusqlite::Error::from)?;
            if blob.len() != self.dimension * size_of::<f32>() {
                return Err(Error::corrupt("a stored vector has the wrong length"));
            }
            let passage = row.get(1)?;
            let has_direction = from_blob(blob).any(|value| value != 0.0);
            if let Some(slot) = slots.get(&passage).copied() {
                let block = Arc::make_mut(&mut self.blocks[slot / BLOCK_VECTORS]);
                let index = slot % BLOCK_VECTORS;
                if has_direction {
                    let start = index * self.dimension;
                    let old = &mut block.values[start..start + self.dimension];
                    for (old, new) in old.iter_mut().zip(from_blob(blob)) {
                        *old = new;
                    }
                } else {
                    block.passages[index] = NO_PASSAGE;
                    slots.remove(&passage);
                }
            } else if has_direction {
                self.push(passage, row.get(2)?, from_blob(blob), slots);
            }
            self.last_seq = row.get(0)?;
        }
        Ok(())
    }

    fn scores(&self, query: &[f32], scope: &Scope) -> Vec<Scored> {
        let values: usize = self.blocks.iter().map(|block| block.values.len()).sum();
        let threads = if values < MIN_PARALLEL_VALUES {
            1
        } else {
            thread::available_parallelism()
                .map_or(1, NonZero::get)
                .min(self.blocks.len())
        };
        if threads == 1 {
            return score_blocks(&self.blocks, query, scope);
        }
        // Scoped threads instead of a pool: starting them takes some microseconds, the scan takes milliseconds, and no
        // threads stay behind in the caller's process.
        thread::scope(|threads_scope| {
            let workers: Vec<_> = self
                .blocks
                .chunks(self.blocks.len().div_ceil(threads))
                .map(|blocks| threads_scope.spawn(|| score_blocks(blocks, query, scope)))
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        })
    }
}

impl VectorSearch for Matrix {
    fn nearest(
        &self,
        query: &[f32],
        limit: usize,
        scope: &Scope,
        accept: &mut dyn FnMut(&Scored) -> Result<bool>,
    ) -> Result<(Vec<Scored>, Mean)> {
        check_dimension(self.dimension, query)?;
        let scores = self.scores(&normalize(query), scope);
        let mean = Mean {
            sum: scores.iter().map(|scored| scored.score).sum(),
            count: scores.len(),
        };
        Ok((take_best(scores, limit, accept)?, mean))
    }
}

fn score_blocks(blocks: &[Arc<Block>], query: &[f32], scope: &Scope) -> Vec<Scored> {
    let mut scores = Vec::new();
    for block in blocks {
        let vectors = block.values.chunks_exact(query.len());
        let places = block.passages.iter().zip(&block.sources);
        scores.extend(
            places
                .zip(vectors)
                .filter(|((passage, source), _)| scope.allows(**source, **passage))
                .map(|((passage, source), vector)| Scored {
                    passage: *passage,
                    source: *source,
                    score: f64::from(dot(vector, query)),
                }),
        );
    }
    scores
}

/// Independent sums let the compiler use vector instructions, which it may not do for a single floating point sum.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 16;
    let (a_chunks, a_rest) = a.as_chunks::<LANES>();
    let (b_chunks, b_rest) = b.as_chunks::<LANES>();
    let mut sums = [0.0; LANES];
    for (a, b) in a_chunks.iter().zip(b_chunks) {
        for lane in 0..LANES {
            sums[lane] += a[lane] * b[lane];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Options, Store};

    #[test]
    fn blobs_round_trip() {
        let vector = [1.0, -0.5, f32::MIN_POSITIVE];
        assert_eq!(from_blob(&to_blob(&vector)).collect::<Vec<_>>(), vector);
        assert_eq!(to_blob(&[1.0]), [0, 0, 0x80, 0x3f]);
    }

    #[test]
    fn dot_handles_every_length() {
        for length in [0, 1, 15, 16, 17, 40] {
            let a: Vec<f32> = (0..length).map(|x| x as f32).collect();
            let expected: f32 = a.iter().map(|x| x * x).sum();
            assert_eq!(dot(&a, &a), expected);
        }
    }

    #[test]
    fn a_query_needs_a_direction() {
        assert_eq!(normalize(&[3.0, 4.0]), [0.6, 0.8]);
        assert_eq!(normalize(&[0.0, 0.0]), [0.0, 0.0]);
        assert!(check_query(&[3.0, 4.0]).is_ok());
        for bad in [&[0.0, 0.0][..], &[f32::NAN, 1.0], &[f32::INFINITY], &[]] {
            assert!(check_query(bad).is_err());
        }
    }

    /// A store with a passage and a vector for each number, and the matrix over them.
    fn filled(count: usize) -> (tempfile::TempDir, Store, VectorCache) {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("memory.db"), Options::default()).unwrap();
        let documents: Vec<_> = (0..count)
            .map(|n| Document::new(format!("d{n}"), "text"))
            .collect();
        store.put_documents(&documents).unwrap();
        let vectors: Vec<_> = (0..count).map(|n| entry(n, n)).collect();
        store.put_vectors("m", &vectors).unwrap();
        (directory, store, VectorCache::default())
    }

    fn entry(document: usize, direction: usize) -> PassageVector {
        let angle = direction as f32 / 10_000.0;
        let reference = SourceKind::Document.item(&format!("d{document}"), 0);
        PassageVector::new(reference, vec![angle.cos(), angle.sin()])
    }

    fn matrix(store: &Store, cache: &VectorCache) -> Arc<Matrix> {
        store
            .database
            .read(|connection| cache.current(connection))
            .unwrap()
            .unwrap();
        lock(&cache.current).clone()
    }

    #[test]
    fn a_change_reads_only_what_changed() {
        let (_directory, store, cache) = filled(2 * BLOCK_VECTORS + 10);
        let first = matrix(&store, &cache);
        assert_eq!(first.blocks.len(), 3);
        assert!(Arc::ptr_eq(&first, &matrix(&store, &cache)));

        // A removal needs nothing at all, because its passage does not come back.
        store.delete_source("d7").unwrap();
        assert!(Arc::ptr_eq(&first, &matrix(&store, &cache)));

        // A replacement goes into its old place, and the other blocks are shared.
        store
            .put_vectors("m", &[entry(BLOCK_VECTORS + 1, 0)])
            .unwrap();
        let second = matrix(&store, &cache);
        assert_eq!(second.len(), first.len());
        assert!(Arc::ptr_eq(&first.blocks[0], &second.blocks[0]));
        assert!(!Arc::ptr_eq(&first.blocks[1], &second.blocks[1]));
        assert!(Arc::ptr_eq(&first.blocks[2], &second.blocks[2]));
        assert_eq!(second.blocks[1].values[2..4], [1.0, 0.0]);
    }

    #[test]
    fn memory_of_many_removed_vectors_is_given_back() {
        let (_directory, store, cache) = filled(40);
        assert_eq!(matrix(&store, &cache).len(), 40);
        for n in 0..10 {
            store.delete_source(&format!("d{n}")).unwrap();
        }
        assert_eq!(matrix(&store, &cache).len(), 40);
        store.delete_source("d10").unwrap();
        let compact = matrix(&store, &cache);
        assert_eq!(compact.len(), 29);
        // A replacement still finds its place.
        store.put_vectors("m", &[entry(20, 0)]).unwrap();
        let replaced = matrix(&store, &cache);
        assert_eq!(replaced.len(), 29);
        assert_eq!(replaced.blocks[0].values[2 * 9..2 * 9 + 2], [1.0, 0.0]);

        store.clear_vectors().unwrap();
        store.put_vectors("m", &[entry(30, 1)]).unwrap();
        assert_eq!(matrix(&store, &cache).len(), 1);
    }

    #[test]
    fn a_dimension_of_zero_is_damage() {
        let (_directory, store, cache) = filled(1);
        store
            .database
            .write(|transaction| meta::set(transaction, meta::VECTOR_DIMENSION, 0))
            .unwrap();
        let found = store
            .database
            .read(|connection| Ok(cache.current(connection).err()));
        assert!(matches!(found.unwrap(), Some(Error::Storage(_))));
    }

    #[test]
    fn many_threads_find_what_one_finds() {
        let dimension = 64;
        let count = 3 * BLOCK_VECTORS + 17;
        let value = |i: usize, d: usize| ((i * 31 + d * 17) % 97) as f32 - 48.0;
        let blocks: Vec<_> = (0..count)
            .collect::<Vec<_>>()
            .chunks(BLOCK_VECTORS)
            .map(|rows| {
                Arc::new(Block {
                    passages: rows.iter().map(|i| *i as i64).collect(),
                    sources: vec![1; rows.len()],
                    values: rows
                        .iter()
                        .flat_map(|i| (0..dimension).map(move |d| value(*i, d)))
                        .collect(),
                })
            })
            .collect();
        let query: Vec<f32> = (0..dimension).map(|d| value(5, d)).collect();
        let scope = Scope::default();
        let alone = score_blocks(&blocks, &query, &scope);
        let matrix = Matrix {
            dimension,
            blocks,
            ..Matrix::default()
        };
        assert!(count * dimension < MIN_PARALLEL_VALUES);
        assert_eq!(matrix.scores(&query, &scope), alone);
        let mut many = matrix.clone();
        for _ in 0..3 {
            many.blocks.extend(matrix.blocks.iter().cloned());
        }
        let parallel = many.scores(&query, &scope);
        assert_eq!(parallel.len(), 4 * count);
        assert_eq!(parallel[..count], alone);
        assert_eq!(parallel[3 * count..], alone);
    }
}
