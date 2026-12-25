use crate::folder::Files;
use crate::runner::Runner;
use crate::slot::Slot;
use crate::{Error, Model, ModelFolder, Result, Settings};

/// A model that reads a question and a passage together and says how well the passage answers it.
///
/// Loads on first use, like [`LocalEmbedder`](crate::LocalEmbedder).
pub struct LocalReranker {
    files: Files,
    settings: Settings,
    runner: Slot<Runner>,
}

impl LocalReranker {
    /// One of the known models.
    ///
    /// # Errors
    ///
    /// [`Error::Missing`] when its files are not in the folder, and [`Error::WrongKind`] for a model that makes vectors.
    pub fn new(folder: &ModelFolder, model: Model, settings: Settings) -> Result<Self> {
        if model.recipe().is_some() {
            return Err(Error::WrongKind {
                model,
                wanted: "scores",
            });
        }
        Ok(Self {
            files: folder.files_of(model)?,
            runner: Slot::new(settings.idle),
            settings,
        })
    }

    /// A score for each passage, in the same order; higher is better.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a file of the model cannot be read or is not the one that was downloaded, and
    /// [`Error::Runtime`] when the model cannot be loaded or run.
    pub fn score(&self, question: &str, passages: &[String]) -> Result<Vec<f64>> {
        let runner = self.runner.get(|| Runner::load(&self.files))?;
        runner.each(passages, self.settings.threads, |passage, pool| {
            let (output, _) = runner.run((question, passage.as_str()), pool)?;
            let score = output
                .first()
                .ok_or_else(|| Error::Runtime("the model returned no score".into()))?;
            Ok(f64::from(*score))
        })
    }

    /// Whether the model is in memory.
    pub fn is_loaded(&self) -> bool {
        self.runner.is_loaded()
    }

    /// Lets go of the model now instead of after [`Settings::idle`]. The next call loads it again.
    pub fn unload(&self) {
        self.runner.unload();
    }
}

#[cfg(feature = "memoryd")]
impl memoryd::Reranker for LocalReranker {
    fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>, memoryd::ModelError> {
        Ok(self.score(query, passages)?)
    }
}
