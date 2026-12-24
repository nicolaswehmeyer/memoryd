//! Vectors supplied by the caller and the exact search over them.

use std::num::NonZero;
use std::sync::{Arc, Mutex};
use std::thread;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::{lock, meta};
use crate::model::check_key;
use crate::search::{Scored, take_best};
use crate::{Error, Reference, Result, SourceKind, sources};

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
    /// Only its direction is kept, because search uses the cosine.
    pub vector: Vec<f32>,
}

/// A passage without a vector, with everything a caller may want to embed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingVector {
    /// The passage or turn.
    pub reference: Reference,
    /// Which piece of a long turn; 0 for documents and short turns.
    pub part: u32,
    /// Title of the source.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `; empty if there are none.
    pub heading: String,
    /// The passage.
    pub text: String,
}

pub(crate) fn put(connection: &Connection, model: &str, vectors: &[PassageVector]) -> Result<()> {
    check_key("model", model)?;
    let Some(first) = vectors.first() else {
        return Ok(());
    };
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
        let blob = to_blob(&normalize(&entry.vector)?);
        let (source, n) = sources::resolve(connection, &entry.reference)?;
        let passage: i64 = connection
            .prepare_cached(
                "SELECT id FROM passages WHERE source_id = ?1 AND n = ?2 AND part = ?3",
            )?
            .query_row(params![source, n, entry.part], |row| row.get(0))
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("{} part {}", entry.reference, entry.part)))?;
        let stored: Option<Vec<u8>> = connection
            .prepare_cached("SELECT embedding FROM vectors WHERE passage_id = ?1")?
            .query_row([passage], |row| row.get(0))
            .optional()?;
        if stored.as_ref() == Some(&blob) {
            continue;
        }
        if stored.is_some() {
            connection
                .prepare_cached("DELETE FROM vectors WHERE passage_id = ?1")?
                .execute([passage])?;
            meta::add(connection, meta::VECTOR_REMOVALS, 1)?;
        }
        connection
            .prepare_cached("INSERT INTO vectors (passage_id, embedding) VALUES (?1, ?2)")?
            .execute(params![passage, blob])?;
    }
    Ok(())
}

/// Removes every vector, which also allows another model.
pub(crate) fn clear(connection: &Connection) -> Result<usize> {
    let removed = connection.execute("DELETE FROM vectors", [])?;
    meta::add(connection, meta::VECTOR_REMOVALS, 1)?;
    meta::remove(connection, meta::VECTOR_MODEL)?;
    meta::remove(connection, meta::VECTOR_DIMENSION)?;
    Ok(removed)
}

pub(crate) fn pending(connection: &Connection, limit: usize) -> Result<Vec<PendingVector>> {
    let mut statement = connection.prepare_cached(
        "SELECT s.kind, s.name, p.n, p.part, s.title, p.heading, p.text FROM passages p \
         JOIN sources s ON s.id = p.source_id \
         WHERE NOT EXISTS (SELECT 1 FROM vectors v WHERE v.passage_id = p.id) ORDER BY p.id LIMIT ?1",
    )?;
    let mut rows = statement.query([i64::try_from(limit).unwrap_or(i64::MAX)])?;
    let mut pending = Vec::new();
    while let Some(row) = rows.next()? {
        let kind = SourceKind::parse(&row.get::<_, String>(0)?)?;
        pending.push(PendingVector {
            reference: kind.item(&row.get::<_, String>(1)?, row.get(2)?),
            part: row.get(3)?,
            title: row.get(4)?,
            heading: row.get(5)?,
            text: row.get(6)?,
        });
    }
    Ok(pending)
}

/// `None` while there are no vectors.
pub(crate) fn dimension(connection: &Connection) -> Result<Option<usize>> {
    let dimension: Option<i64> = meta::get(connection, meta::VECTOR_DIMENSION)?;
    Ok(dimension.and_then(|dimension| usize::try_from(dimension).ok()))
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

fn normalize(vector: &[f32]) -> Result<Vec<f32>> {
    let square: f64 = vector.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
    if !(square.is_finite() && square > 0.0) {
        return Err(Error::invalid(
            "vector",
            "needs finite numbers that are not all zero",
        ));
    }
    // An exported vector must come back bit for bit, so what already has unit length is left alone.
    if (square - 1.0).abs() < 1e-6 {
        return Ok(vector.to_vec());
    }
    let length = square.sqrt();
    Ok(vector
        .iter()
        .map(|x| (f64::from(*x) / length) as f32)
        .collect())
}

pub(crate) fn to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub(crate) fn from_blob(blob: &[u8]) -> impl Iterator<Item = f32> {
    let (values, _) = blob.as_chunks::<4>();
    values.iter().map(|bytes| f32::from_le_bytes(*bytes))
}

/// Finds the passages whose vectors point in the direction of a query. The exact scan is the only implementation; an
/// approximate index can take its place here.
pub(crate) trait VectorSearch {
    /// The best `limit` passages that `accept` lets through, with their cosine similarity, best first.
    fn nearest(
        &self,
        query: &[f32],
        limit: usize,
        accept: &mut dyn FnMut(i64) -> Result<bool>,
    ) -> Result<Vec<Scored>>;
}

/// Every vector of the store in memory. Reading them from the file for each query would cost more than comparing them.
#[derive(Clone, Default)]
struct Matrix {
    dimension: usize,
    /// State of the store this was read from.
    removals: i64,
    last_seq: i64,
    blocks: Vec<Arc<Block>>,
}

#[derive(Clone, Default)]
struct Block {
    passages: Vec<i64>,
    /// `dimension` values per passage, one after the other.
    values: Vec<f32>,
}

/// Keeps the matrix between queries and reads only what other calls and processes have added since.
#[derive(Default)]
pub(crate) struct VectorCache(Mutex<Arc<Matrix>>);

impl VectorCache {
    /// The search over the current vectors; `None` when the store has none.
    pub(crate) fn current(&self, connection: &Connection) -> Result<Option<Arc<dyn VectorSearch>>> {
        let Some(dimension) = dimension(connection)? else {
            return Ok(None);
        };
        let removals = meta::count(connection, meta::VECTOR_REMOVALS)?;
        let last_seq: i64 = connection
            .prepare_cached("SELECT coalesce(max(seq), 0) FROM vectors")?
            .query_row([], |row| row.get(0))?;

        let mut cached = lock(&self.0);
        // A cache that is ahead of this snapshot is fine: the caller skips passages it does not see.
        let usable = cached.dimension == dimension && cached.removals >= removals;
        if !usable || (cached.removals == removals && cached.last_seq < last_seq) {
            let mut matrix = if usable {
                Matrix::clone(&cached)
            } else {
                Matrix {
                    dimension,
                    removals,
                    ..Matrix::default()
                }
            };
            matrix.load(connection)?;
            *cached = Arc::new(matrix);
        }
        Ok(Some(cached.clone()))
    }
}

impl Matrix {
    fn load(&mut self, connection: &Connection) -> Result<()> {
        let mut statement = connection.prepare_cached(
            "SELECT seq, passage_id, embedding FROM vectors WHERE seq > ?1 ORDER BY seq",
        )?;
        let mut rows = statement.query([self.last_seq])?;
        while let Some(row) = rows.next()? {
            if self
                .blocks
                .last()
                .is_none_or(|block| block.passages.len() == BLOCK_VECTORS)
            {
                self.blocks.push(Arc::default());
            }
            let Some(block) = self.blocks.last_mut().map(Arc::make_mut) else {
                continue;
            };
            let blob = row.get_ref(2)?.as_blob().map_err(rusqlite::Error::from)?;
            if blob.len() != self.dimension * size_of::<f32>() {
                return Err(Error::corrupt("a stored vector has the wrong length"));
            }
            block.passages.push(row.get(1)?);
            block.values.extend(from_blob(blob));
            self.last_seq = row.get(0)?;
        }
        Ok(())
    }

    fn scores(&self, query: &[f32]) -> Vec<Scored> {
        let values: usize = self.blocks.iter().map(|block| block.values.len()).sum();
        let threads = if values < MIN_PARALLEL_VALUES {
            1
        } else {
            thread::available_parallelism()
                .map_or(1, NonZero::get)
                .min(self.blocks.len())
        };
        if threads == 1 {
            return score_blocks(&self.blocks, query);
        }
        // Scoped threads instead of a pool: starting them takes some microseconds, the scan takes milliseconds, and no
        // threads stay behind in the caller's process.
        thread::scope(|scope| {
            let workers: Vec<_> = self
                .blocks
                .chunks(self.blocks.len().div_ceil(threads))
                .map(|blocks| scope.spawn(|| score_blocks(blocks, query)))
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
        accept: &mut dyn FnMut(i64) -> Result<bool>,
    ) -> Result<Vec<Scored>> {
        check_dimension(self.dimension, query)?;
        take_best(self.scores(&normalize(query)?), limit, accept)
    }
}

fn score_blocks(blocks: &[Arc<Block>], query: &[f32]) -> Vec<Scored> {
    let mut scores = Vec::with_capacity(blocks.len() * BLOCK_VECTORS);
    for block in blocks {
        let vectors = block.values.chunks_exact(query.len());
        scores.extend(
            block
                .passages
                .iter()
                .zip(vectors)
                .map(|(passage, vector)| Scored {
                    passage: *passage,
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
    fn only_a_direction_can_be_normalized() {
        assert_eq!(normalize(&[3.0, 4.0]).unwrap(), [0.6, 0.8]);
        for bad in [&[0.0, 0.0][..], &[f32::NAN, 1.0], &[f32::INFINITY], &[]] {
            assert!(normalize(bad).is_err());
        }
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
                    values: rows
                        .iter()
                        .flat_map(|i| (0..dimension).map(move |d| value(*i, d)))
                        .collect(),
                })
            })
            .collect();
        let query: Vec<f32> = (0..dimension).map(|d| value(5, d)).collect();
        let alone = score_blocks(&blocks, &query);
        let matrix = Matrix {
            dimension,
            blocks,
            ..Matrix::default()
        };
        assert!(count * dimension < MIN_PARALLEL_VALUES);
        assert_eq!(matrix.scores(&query), alone);
        let mut many = matrix.clone();
        for _ in 0..3 {
            many.blocks.extend(matrix.blocks.iter().cloned());
        }
        let parallel = many.scores(&query);
        assert_eq!(parallel.len(), 4 * count);
        assert_eq!(parallel[..count], alone);
        assert_eq!(parallel[3 * count..], alone);
    }
}
