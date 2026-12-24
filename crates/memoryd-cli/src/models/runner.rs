//! Runs a model on this machine.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use memoryd::{Embedder, ModelError, Reranker};
use rten::{ModelOptions, NodeId, RunOptions, ThreadPool};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use tokenizers::{EncodeInput, Tokenizer, TruncationParams};

use super::catalog::{Embedding, Pooling};

/// What all of these models can read at once.
const MAX_TOKENS: usize = 512;
/// More threads get in each other's way.
const MAX_THREADS: usize = 16;

struct Runner {
    model: rten::Model,
    tokenizer: Tokenizer,
    tokens: NodeId,
    mask: NodeId,
    /// Some models have no use for the kind of a token.
    kinds: Option<NodeId>,
    output: NodeId,
}

impl Runner {
    fn load(folder: &Path) -> Result<Self, ModelError> {
        let model = ModelOptions::with_all_ops()
            .prepack_weights(true)
            .load_file(folder.join("model.onnx"))?;
        let mut tokenizer = Tokenizer::from_file(folder.join("tokenizer.json"))?;
        tokenizer.with_padding(None);
        tokenizer.with_truncation(Some(TruncationParams {
            max_length: MAX_TOKENS,
            ..TruncationParams::default()
        }))?;
        Ok(Self {
            tokens: model.node_id("input_ids")?,
            mask: model.node_id("attention_mask")?,
            kinds: model.find_node("token_type_ids"),
            output: *model
                .output_ids()
                .first()
                .ok_or("the model has no output")?,
            model,
            tokenizer,
        })
    }

    /// The first output of the model for one text, row by row.
    fn run<'s>(
        &self,
        input: impl Into<EncodeInput<'s>>,
        pool: &Arc<ThreadPool>,
    ) -> Result<Vec<f32>, ModelError> {
        let encoding = self.tokenizer.encode(input, true)?;
        let shape = [1, encoding.len()];
        let numbers = |values: &[u32]| {
            let values: Vec<i32> = values.iter().map(|value| value.cast_signed()).collect();
            NdTensor::<i32, 2>::from_data(shape, values)
        };
        let mut inputs = vec![
            (self.tokens, numbers(encoding.get_ids()).into()),
            (self.mask, numbers(encoding.get_attention_mask()).into()),
        ];
        if let Some(kinds) = self.kinds {
            inputs.push((kinds, numbers(encoding.get_type_ids()).into()));
        }
        let options = RunOptions::default().with_thread_pool(Some(Arc::clone(pool)));
        let [output] = self.model.run_n(inputs, [self.output], Some(options))?;
        let output: rten_tensor::Tensor<f32> = output.try_into()?;
        Ok(output.to_vec())
    }

    /// Works on every item, on several threads with one item each. That is faster than several threads for one item, and
    /// an item gives the same result whatever is next to it.
    fn each<T: Sync, R: Send>(
        items: &[T],
        work: impl Fn(&T, &Arc<ThreadPool>) -> Result<R, ModelError> + Sync,
    ) -> Result<Vec<R>, ModelError> {
        let threads = cores().min(items.len());
        let next = AtomicUsize::new(0);
        let done = Mutex::new(Vec::with_capacity(items.len()));
        thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    let pool = Arc::new(ThreadPool::with_num_threads(1));
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else { break };
                        let result = work(item, &pool);
                        let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                        if result.is_err() {
                            next.store(items.len(), Ordering::Relaxed);
                        }
                        done.push((index, result));
                    }
                });
            }
        });
        let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
        done.sort_by_key(|(index, _)| *index);
        done.into_iter().map(|(_, result)| result).collect()
    }
}

fn cores() -> usize {
    thread::available_parallelism().map_or(1, |cores| cores.get().min(MAX_THREADS))
}

pub struct LocalEmbedder {
    runner: Runner,
    embedding: Embedding,
}

impl LocalEmbedder {
    pub fn load(folder: &Path, embedding: Embedding) -> Result<Self, ModelError> {
        Ok(Self {
            runner: Runner::load(folder)?,
            embedding,
        })
    }

    pub fn min_similarity(&self) -> f64 {
        self.embedding.min_similarity
    }

    fn embed(&self, text: String, pool: &Arc<ThreadPool>) -> Result<Vec<f32>, ModelError> {
        let tokens = self.runner.run(text, pool)?;
        Ok(pool_tokens(&tokens, self.embedding.pooling))
    }
}

/// The dimension of every embedding model of the catalog.
const DIMENSION: usize = 384;

fn pool_tokens(tokens: &[f32], pooling: Pooling) -> Vec<f32> {
    match pooling {
        Pooling::First => tokens.iter().take(DIMENSION).copied().collect(),
        // The store brings a vector to unit length, so the sum is as good as the mean.
        Pooling::Mean => {
            let mut sum = vec![0.0; DIMENSION];
            for token in tokens.as_chunks::<DIMENSION>().0 {
                for (sum, value) in sum.iter_mut().zip(token) {
                    *sum += value;
                }
            }
            sum
        }
    }
}

impl Embedder for LocalEmbedder {
    fn model(&self) -> &str {
        self.embedding.id
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        Runner::each(texts, |text, pool| {
            self.embed(format!("{}{text}", self.embedding.before_passage), pool)
        })
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        let pool = Arc::new(ThreadPool::with_num_threads(cores().min(4)));
        self.embed(format!("{}{text}", self.embedding.before_question), &pool)
    }
}

pub struct LocalReranker(Runner);

impl LocalReranker {
    pub fn load(folder: &Path) -> Result<Self, ModelError> {
        Runner::load(folder).map(Self)
    }
}

impl Reranker for LocalReranker {
    fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        Runner::each(passages, |passage, pool| {
            let output = self.0.run((query, passage.as_str()), pool)?;
            let score = output.first().ok_or("the model returned no score")?;
            Ok(f64::from(*score))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_keeps_its_order_and_stops_at_an_error() {
        let items: Vec<usize> = (0..100).collect();
        let doubled = Runner::each(&items, |item, _| Ok(item * 2)).unwrap();
        assert_eq!(doubled, (0..100).map(|n| n * 2).collect::<Vec<_>>());
        let failed = Runner::each(&items, |item, _| match item {
            7 => Err("seven".into()),
            _ => Ok(()),
        });
        assert!(failed.is_err());
        assert!(
            Runner::each(&[] as &[u8], |_, _| Ok(()))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn tokens_become_one_vector() {
        let tokens: Vec<f32> = [1.0, 3.0]
            .iter()
            .flat_map(|value| vec![*value; DIMENSION])
            .collect();
        assert_eq!(pool_tokens(&tokens, Pooling::First), vec![1.0; DIMENSION]);
        assert_eq!(pool_tokens(&tokens, Pooling::Mean), vec![4.0; DIMENSION]);
    }
}
