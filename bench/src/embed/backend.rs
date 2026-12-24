//! Runs the models.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, anyhow, ensure};
use fastembed::{
    InitOptionsUserDefined, Pooling, RerankInitOptionsUserDefined, TextEmbedding, TextRerank,
    TokenizerFiles, UserDefinedEmbeddingModel, UserDefinedRerankingModel,
};
use model2vec_rs::model::StaticModel;
use sha2::{Digest, Sha256};

use super::Model;
use crate::fetch;

/// More sessions of the runtime get in each other's way.
const MAX_THREADS: usize = 20;
const TRANSFORMER_DIMENSION: usize = 384;

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

pub enum Backend {
    Static(StaticModel),
    Transformer(Transformer),
}

/// One session per thread, each with a single thread of its own, and the vectors computed so far.
pub struct Transformer {
    sessions: Mutex<Vec<TextEmbedding>>,
    known: Mutex<VectorFile>,
}

impl Backend {
    pub fn load(cache: &Path, model: Model) -> Result<Self> {
        let mut files = Vec::new();
        for file in model.files() {
            files.push(fs::read(fetch::verified(cache, file)?)?);
        }
        match model {
            Model::Static => {
                let [config, tokenizer, weights] = files.as_slice() else {
                    return Err(anyhow!("the static model has three files"));
                };
                let model = StaticModel::from_bytes(tokenizer, weights, config, None)?;
                Ok(Self::Static(model))
            }
            Model::Transformer | Model::Bge => {
                let files: [Vec<u8>; 5] = files
                    .try_into()
                    .map_err(|_| anyhow!("the transformer has five files"))?;
                let known = cache.join("vectors").join(model.vector_file());
                Ok(Self::Transformer(Transformer::load(&known, files)?))
            }
        }
    }

    /// Threads a call with many texts uses.
    pub fn threads(&self) -> usize {
        match self {
            Self::Static(_) => cores(),
            Self::Transformer(_) => cores().min(MAX_THREADS),
        }
    }

    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        match self {
            Self::Static(model) => Ok(model.encode(texts)),
            Self::Transformer(transformer) => transformer.embed(texts),
        }
    }

    /// Like [`embed`](Self::embed), but always runs the model.
    pub fn compute(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        match self {
            Self::Static(model) => Ok(model.encode(texts)),
            Self::Transformer(transformer) => transformer.compute(texts),
        }
    }
}

impl Transformer {
    fn load(known: &Path, files: [Vec<u8>; 5]) -> Result<Self> {
        let [config, tokenizer, special_tokens, tokenizer_config, weights] = files;
        let model = UserDefinedEmbeddingModel::new(
            weights,
            TokenizerFiles {
                tokenizer_file: tokenizer,
                config_file: config,
                special_tokens_map_file: special_tokens,
                tokenizer_config_file: tokenizer_config,
            },
        )
        .with_pooling(Pooling::Cls);
        let sessions = (0..cores().min(MAX_THREADS))
            .map(|_| {
                let options = InitOptionsUserDefined::default()
                    .with_intra_threads(1)
                    // These kernels share a unit between the cores of some processors and do not scale there.
                    .with_session_config("mlas.disable_kleidiai", "1");
                TextEmbedding::try_new_from_user_defined(model.clone(), options)
                    .map_err(|error| anyhow!("loading the transformer: {error}"))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            sessions: Mutex::new(sessions),
            known: Mutex::new(VectorFile::open(known)?),
        })
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let keys: Vec<Key> = texts.iter().map(|text| key(text)).collect();
        let missing: HashMap<Key, &String> = {
            let known = self.known.lock().map_err(|_| poisoned())?;
            keys.iter()
                .copied()
                .zip(texts)
                .filter(|(key, _)| !known.vectors.contains_key(key))
                .collect()
        };
        if !missing.is_empty() {
            let (new, texts): (Vec<Key>, Vec<String>) = missing
                .into_iter()
                .map(|(key, text)| (key, text.clone()))
                .unzip();
            let vectors = self.compute(&texts)?;
            let mut known = self.known.lock().map_err(|_| poisoned())?;
            known.add(new.into_iter().zip(vectors))?;
        }
        let known = self.known.lock().map_err(|_| poisoned())?;
        keys.iter()
            .map(|key| {
                let vector = known.vectors.get(key);
                vector.cloned().context("a vector was not computed")
            })
            .collect()
    }

    /// One text at a time, so that a vector does not depend on the texts next to it, the longest first.
    fn compute(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut order: Vec<usize> = (0..texts.len()).collect();
        order.sort_by_key(|&index| Reverse(texts[index].len()));
        let next = AtomicUsize::new(0);
        let mut sessions = self.sessions.lock().map_err(|_| poisoned())?;
        let mut computed: Vec<(usize, Vec<f32>)> = std::thread::scope(|scope| {
            let workers: Vec<_> = sessions
                .iter_mut()
                .take(texts.len())
                .map(|session| {
                    let (next, order) = (&next, &order);
                    scope.spawn(move || {
                        let mut computed = Vec::new();
                        while let Some(&index) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let vector = session
                                .embed(&texts[index..=index], None)
                                .map_err(|error| anyhow!("embedding a text: {error}"))?
                                .pop()
                                .context("the transformer returned nothing")?;
                            computed.push((index, vector));
                        }
                        Ok(computed)
                    })
                })
                .collect();
            let mut all = Vec::with_capacity(texts.len());
            for worker in workers {
                let computed: Result<_> = worker.join().map_err(|_| poisoned())?;
                all.extend(computed?);
            }
            Ok::<_, anyhow::Error>(all)
        })?;
        computed.sort_by_key(|(index, _)| *index);
        Ok(computed.into_iter().map(|(_, vector)| vector).collect())
    }
}

/// One session per thread, each with a single thread of its own.
pub struct CrossEncoder {
    sessions: Vec<Mutex<TextRerank>>,
}

impl CrossEncoder {
    pub fn load(cache: &Path) -> Result<Self> {
        let read = |index: usize| -> Result<Vec<u8>> {
            Ok(fs::read(fetch::verified(cache, &fetch::RERANKER[index])?)?)
        };
        let model = UserDefinedRerankingModel::new(
            read(4)?,
            TokenizerFiles {
                config_file: read(0)?,
                tokenizer_file: read(1)?,
                special_tokens_map_file: read(2)?,
                tokenizer_config_file: read(3)?,
            },
        );
        let sessions = (0..cores().min(MAX_THREADS))
            .map(|_| {
                let options = RerankInitOptionsUserDefined::default()
                    .with_intra_threads(1)
                    .with_session_config("mlas.disable_kleidiai", "1");
                TextRerank::try_new_from_user_defined(model.clone(), options)
                    .map(Mutex::new)
                    .map_err(|error| anyhow!("loading the reranker: {error}"))
            })
            .collect::<Result<_>>()?;
        Ok(Self { sessions })
    }

    /// Every pair by itself, so that a score does not depend on the other passages.
    pub fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>> {
        let next = AtomicUsize::new(0);
        let scores = Mutex::new(vec![0.0; passages.len()]);
        std::thread::scope(|scope| {
            let workers: Vec<_> = self
                .sessions
                .iter()
                .take(passages.len())
                .map(|session| {
                    let (next, scores) = (&next, &scores);
                    scope.spawn(move || -> Result<()> {
                        let mut session = session.lock().map_err(|_| poisoned())?;
                        while let Some(passage) = {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            passages.get(index).map(|passage| (index, passage))
                        } {
                            let (index, text) = passage;
                            let result = session
                                .rerank(query, [text.as_str()], false, None)
                                .map_err(|error| anyhow!("reranking: {error}"))?;
                            let score = result.first().context("the reranker returned nothing")?;
                            scores.lock().map_err(|_| poisoned())?[index] = f64::from(score.score);
                        }
                        Ok(())
                    })
                })
                .collect();
            for worker in workers {
                worker.join().map_err(|_| poisoned())??;
            }
            Ok::<_, anyhow::Error>(())
        })?;
        scores.into_inner().map_err(|_| poisoned())
    }
}

fn poisoned() -> anyhow::Error {
    anyhow!("a thread panicked while embedding")
}

/// The first half of the SHA-256 of a text.
type Key = [u8; 16];

fn key(text: &str) -> Key {
    let mut key = Key::default();
    key.copy_from_slice(&Sha256::digest(text.as_bytes())[..16]);
    key
}

/// Vectors on disk, each behind its key, because computing those of LongMemEval takes long.
struct VectorFile {
    file: File,
    vectors: HashMap<Key, Vec<f32>>,
}

const RECORD: usize = size_of::<Key>() + TRANSFORMER_DIMENSION * size_of::<f32>();

impl VectorFile {
    fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(path)?;
        let bytes = fs::read(path)?;
        let mut vectors = HashMap::new();
        for record in bytes.as_chunks::<RECORD>().0 {
            let (key, vector) = record.split_at(size_of::<Key>());
            let values = vector.as_chunks::<{ size_of::<f32>() }>().0;
            vectors.insert(
                Key::try_from(key)?,
                values
                    .iter()
                    .map(|value| f32::from_le_bytes(*value))
                    .collect(),
            );
        }
        // An interrupted run can leave half a record.
        file.set_len((bytes.len() / RECORD * RECORD) as u64)?;
        Ok(Self { file, vectors })
    }

    fn add(&mut self, new: impl Iterator<Item = (Key, Vec<f32>)>) -> Result<()> {
        let mut bytes = Vec::new();
        for (key, vector) in new {
            ensure!(
                vector.len() == TRANSFORMER_DIMENSION,
                "unexpected dimension"
            );
            bytes.extend(key);
            bytes.extend(vector.iter().flat_map(|value| value.to_le_bytes()));
            self.vectors.insert(key, vector);
        }
        self.file.write_all(&bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_survive_and_half_a_record_does_not() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vectors.bin");
        let vector = |value: f32| vec![value; TRANSFORMER_DIMENSION];
        let mut file = VectorFile::open(&path).unwrap();
        file.add([(key("a"), vector(0.5))].into_iter()).unwrap();
        file.file.write_all(&[1; 7]).unwrap();
        let mut file = VectorFile::open(&path).unwrap();
        file.add([(key("b"), vector(2.0))].into_iter()).unwrap();
        let file = VectorFile::open(&path).unwrap();
        assert_eq!(file.vectors.len(), 2);
        assert_eq!(file.vectors[&key("b")], vector(2.0));
    }
}
