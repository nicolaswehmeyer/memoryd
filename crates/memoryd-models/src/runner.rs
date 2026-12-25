//! Runs a model in the ONNX format.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use rten::{ModelOptions, NodeId, RunOptions, ThreadPool};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use tokenizers::{EncodeInput, Tokenizer, TruncationParams};

use crate::folder::Files;
use crate::memory::ReturnFreeMemory;
use crate::{Error, Result};

/// What all of these models can read at once.
const MAX_TOKENS: usize = 512;

type Failure = Box<dyn std::error::Error + Send + Sync>;

pub(crate) struct Runner {
    model: rten::Model,
    tokenizer: Tokenizer,
    tokens: NodeId,
    mask: NodeId,
    /// Some models have no use for the kind of a token.
    kinds: Option<NodeId>,
    output: NodeId,
    /// The last field, so that it is dropped after the others.
    _memory: ReturnFreeMemory,
}

impl Runner {
    pub(crate) fn load(files: &Files) -> Result<Self> {
        let tokenizer = files.read("tokenizer.json")?;
        let model = files.read("model.onnx")?;
        Self::new(&tokenizer, model).map_err(Error::Runtime)
    }

    fn new(tokenizer: &[u8], model: Vec<u8>) -> Result<Self, Failure> {
        let mut tokenizer = Tokenizer::from_bytes(tokenizer)?;
        tokenizer.with_padding(None);
        tokenizer.with_truncation(Some(TruncationParams {
            max_length: MAX_TOKENS,
            ..TruncationParams::default()
        }))?;
        let model = ModelOptions::with_all_ops()
            .prepack_weights(true)
            .load(model)?;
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
            _memory: ReturnFreeMemory,
        })
    }

    /// The first output of the model for one text, row by row, and the length of a row.
    pub(crate) fn run<'s>(
        &self,
        input: impl Into<EncodeInput<'s>>,
        pool: &Arc<ThreadPool>,
    ) -> Result<(Vec<f32>, usize)> {
        self.infer(input.into(), pool).map_err(Error::Runtime)
    }

    /// The same for a single text, with several threads for it.
    pub(crate) fn run_alone<'s>(
        &self,
        input: impl Into<EncodeInput<'s>>,
        threads: usize,
    ) -> Result<(Vec<f32>, usize)> {
        // More than four do not make one short text faster.
        self.run(
            input,
            &Arc::new(ThreadPool::with_num_threads(threads.min(4))),
        )
    }

    fn infer(
        &self,
        input: EncodeInput<'_>,
        pool: &Arc<ThreadPool>,
    ) -> Result<(Vec<f32>, usize), Failure> {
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
        let row = output.shape().last().copied().unwrap_or(0);
        Ok((output.to_vec(), row))
    }

    /// Works on every item, on several threads with one item each. That is faster than several threads for one item, and
    /// an item gives the same result whatever is next to it.
    pub(crate) fn each<T: Sync, R: Send>(
        &self,
        items: &[T],
        threads: usize,
        work: impl Fn(&T, &Arc<ThreadPool>) -> Result<R> + Sync,
    ) -> Result<Vec<R>> {
        each(items, threads, work)
    }
}

fn each<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    work: impl Fn(&T, &Arc<ThreadPool>) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    thread::scope(|scope| {
        for _ in 0..threads.min(items.len()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_keeps_its_order_and_stops_at_an_error() {
        let items: Vec<usize> = (0..100).collect();
        let doubled = each(&items, 8, |item, _| Ok(item * 2)).unwrap();
        assert_eq!(doubled, (0..100).map(|n| n * 2).collect::<Vec<_>>());
        let failed = each(&items, 8, |item, _| match item {
            7 => Err(Error::Runtime("seven".into())),
            _ => Ok(()),
        });
        assert!(failed.is_err());
        assert!(each(&[] as &[u8], 8, |_, _| Ok(())).unwrap().is_empty());
    }
}
