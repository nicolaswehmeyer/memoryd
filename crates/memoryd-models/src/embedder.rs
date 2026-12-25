use std::path::Path;

use crate::folder::Files;
use crate::runner::Runner;
use crate::slot::{Lease, Slot};
use crate::{Error, Model, ModelFolder, Pooling, Recipe, Result, Settings};

/// A model that turns text into vectors.
///
/// Loads on first use, so making one costs nothing and the first call takes longer. Can be shared between threads; calls
/// run side by side, each with up to [`Settings::threads`] threads.
pub struct LocalEmbedder {
    files: Files,
    recipe: Recipe,
    settings: Settings,
    runner: Slot<Runner>,
}

impl LocalEmbedder {
    /// One of the known models.
    ///
    /// # Errors
    ///
    /// [`Error::Missing`] when its files are not in the folder, and [`Error::WrongKind`] for a reranker.
    pub fn new(folder: &ModelFolder, model: Model, settings: Settings) -> Result<Self> {
        let recipe = model.recipe().ok_or(Error::WrongKind {
            model,
            wanted: "vectors",
        })?;
        Ok(Self::with(folder.files_of(model)?, recipe, settings))
    }

    /// A model of your own: a folder with `model.onnx`, which takes `input_ids`, `attention_mask` and optionally
    /// `token_type_ids`, and the `tokenizer.json` that belongs to it. The files are read on first use.
    pub fn from_files(folder: impl AsRef<Path>, recipe: Recipe, settings: Settings) -> Self {
        Self::with(Files::unknown(folder.as_ref()), recipe, settings)
    }

    fn with(files: Files, recipe: Recipe, settings: Settings) -> Self {
        Self {
            files,
            recipe,
            runner: Slot::new(settings.idle),
            settings,
        }
    }

    /// How the model is used, with its name.
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// A vector for each passage, in the same order.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a file of the model cannot be read or is not the one that was downloaded, and
    /// [`Error::Runtime`] when the model cannot be loaded or run.
    pub fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let runner = self.runner()?;
        let before = &self.recipe.before_passage;
        runner.each(texts, self.settings.threads, |text, pool| {
            self.pooled(runner.run(format!("{before}{text}"), pool)?)
        })
    }

    /// The vector of a question.
    ///
    /// # Errors
    ///
    /// Those of [`embed_passages`](Self::embed_passages).
    pub fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let runner = self.runner()?;
        let text = format!("{}{text}", self.recipe.before_question);
        self.pooled(runner.run_alone(text, self.settings.threads)?)
    }

    /// Whether the model is in memory.
    pub fn is_loaded(&self) -> bool {
        self.runner.is_loaded()
    }

    /// Lets go of the model now instead of after [`Settings::idle`]. The next call loads it again.
    pub fn unload(&self) {
        self.runner.unload();
    }

    fn runner(&self) -> Result<Lease<'_, Runner>> {
        self.runner.get(|| Runner::load(&self.files))
    }

    fn pooled(&self, (tokens, dimension): (Vec<f32>, usize)) -> Result<Vec<f32>> {
        if dimension == 0 || tokens.len() < dimension {
            return Err(Error::Runtime("the model returned no vector".into()));
        }
        Ok(pool(&tokens, dimension, self.recipe.pooling))
    }
}

/// `tokens` has one row of `dimension` values for each token, or a single one when the model has done it already.
fn pool(tokens: &[f32], dimension: usize, pooling: Pooling) -> Vec<f32> {
    match pooling {
        Pooling::First => tokens[..dimension].to_vec(),
        Pooling::Mean => {
            let mut mean = vec![0.0; dimension];
            let rows = tokens.len() / dimension;
            for token in tokens.chunks_exact(dimension) {
                for (sum, value) in mean.iter_mut().zip(token) {
                    *sum += value / rows as f32;
                }
            }
            mean
        }
    }
}

#[cfg(feature = "memoryd")]
impl memoryd::Embedder for LocalEmbedder {
    fn model(&self) -> &str {
        &self.recipe.id
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, memoryd::ModelError> {
        Ok(self.embed_passages(texts)?)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, memoryd::ModelError> {
        Ok(self.embed_query(text)?)
    }

    fn min_similarity(&self) -> Option<f64> {
        self.recipe.min_similarity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_become_one_vector() {
        let tokens = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(pool(&tokens, 2, Pooling::First), [1.0, 2.0]);
        assert_eq!(pool(&tokens, 2, Pooling::Mean), [2.0, 3.0]);
        assert_eq!(pool(&tokens, 4, Pooling::Mean), tokens);
    }

    #[test]
    fn files_that_are_no_model_are_an_error_of_the_first_call() {
        let folder = tempfile::tempdir().unwrap();
        let recipe = Recipe::new("own", Pooling::Mean);
        let embedder = LocalEmbedder::from_files(folder.path(), recipe, Settings::default());
        let error = embedder.embed_query("heron").unwrap_err();
        assert!(matches!(error, Error::File { .. }), "{error}");
        for name in ["model.onnx", "tokenizer.json"] {
            std::fs::write(folder.path().join(name), "no model").unwrap();
        }
        let error = embedder.embed_query("heron").unwrap_err();
        assert!(matches!(error, Error::Runtime(_)), "{error}");
        assert!(!embedder.is_loaded());
    }
}
