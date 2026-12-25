use std::path::PathBuf;
use std::time::Duration;

use memoryd_models::Settings;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use crate::error::detached;
use crate::folder::{self, Named};
use crate::recipe::Given;

/// The default of `idle`, in seconds.
const IDLE: f64 = Settings::DEFAULT_IDLE.as_secs() as f64;

fn settings(threads: Option<usize>, idle: Option<f64>) -> PyResult<Settings> {
    let idle = idle
        .map(Duration::try_from_secs_f64)
        .transpose()
        .map_err(|error| PyValueError::new_err(format!("idle: {error}")))?;
    let settings = Settings::default().idle(idle);
    Ok(match threads {
        Some(threads) => settings.threads(threads),
        None => settings,
    })
}

/// A vector as `array.array("f")`, which every consumer of buffers can read.
fn array<'py>(py: Python<'py>, vector: &[f32]) -> PyResult<Bound<'py, PyAny>> {
    let bytes: Vec<u8> = vector
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect();
    py.import("array")?
        .getattr("array")?
        .call1(("f", PyBytes::new(py, &bytes)))
}

/// A model that turns text into vectors, usable as the embedder of a memoryd store.
///
/// ``model`` is the name of a known model, whose files have to be in ``folder`` already, see :func:`download`; without
/// ``folder`` in the cache folder of the user. By default it is ``compact``, which knows a hundred languages. Raises
/// :class:`ModelNotFoundError` when the files are not there, and :class:`WrongKindError` for a reranker.
/// :meth:`from_files` takes a model of your own.
///
/// ``threads`` is the most threads at a time, from 1 to 16; a batch is divided among them, one text for each. By default
/// half of the processors and at most 4, so that an application stays responsive. ``idle`` says how long the model stays in
/// memory after its last use, in seconds: five minutes by default, and ``None`` for as long as this object exists.
///
/// Loads on first use, so making one costs nothing and the first call takes longer. Can be shared between threads; calls
/// run side by side, and other Python threads run meanwhile.
#[pyclass(frozen, module = "memoryd_models")]
pub struct LocalEmbedder(memoryd_models::LocalEmbedder);

#[pymethods]
impl LocalEmbedder {
    #[new]
    #[pyo3(signature = (model = Named::DEFAULT, folder = None, *, threads = None, idle = IDLE))]
    fn new(
        py: Python<'_>,
        model: Named,
        folder: Option<PathBuf>,
        threads: Option<usize>,
        idle: Option<f64>,
    ) -> PyResult<Self> {
        let settings = settings(threads, idle)?;
        detached(py, || {
            memoryd_models::LocalEmbedder::new(&folder::open(folder)?, model.0, settings)
        })
        .map(Self)
    }

    /// A model of your own: a folder with ``model.onnx``, which takes ``input_ids``, ``attention_mask`` and optionally
    /// ``token_type_ids``, and the ``tokenizer.json`` that belongs to it.
    ///
    /// The files are read on first use. ``recipe`` says how the model is used.
    #[staticmethod]
    #[pyo3(signature = (folder, recipe, *, threads = None, idle = IDLE))]
    fn from_files(
        folder: PathBuf,
        recipe: Given,
        threads: Option<usize>,
        idle: Option<f64>,
    ) -> PyResult<Self> {
        let settings = settings(threads, idle)?;
        let embedder = memoryd_models::LocalEmbedder::from_files(folder, recipe.0, settings);
        Ok(Self(embedder))
    }

    /// What a store records with its vectors. Changes with everything that changes the vectors.
    #[getter]
    fn model(&self) -> &str {
        &self.0.recipe().id
    }

    /// The cosine similarity that questions about something else stay below in 95 of 100 cases, if somebody has measured
    /// it.
    #[getter]
    fn min_similarity(&self) -> Option<f64> {
        self.0.recipe().min_similarity
    }

    /// A vector for each passage, in the same order. Raises :class:`ModelFileError` when a file of the model cannot
    /// be read or is not the one that was downloaded, and :class:`ModelRuntimeError` when the model cannot be
    /// loaded or run.
    #[pyo3(signature = (texts, /))]
    fn embed_passages<'py>(
        &self,
        py: Python<'py>,
        texts: Vec<String>,
    ) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let vectors = detached(py, || self.0.embed_passages(&texts))?;
        vectors.iter().map(|vector| array(py, vector)).collect()
    }

    /// The vector of a question. Raises :class:`ModelFileError` when a file of the model cannot be read or is not
    /// the one that was downloaded, and :class:`ModelRuntimeError` when the model cannot be loaded or run.
    #[pyo3(signature = (text, /))]
    fn embed_query<'py>(&self, py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyAny>> {
        array(py, &detached(py, || self.0.embed_query(text))?)
    }

    /// Whether the model is in memory. False while it is still being loaded.
    fn is_loaded(&self) -> bool {
        self.0.is_loaded()
    }

    /// Lets go of the model now instead of after ``idle``. The next call loads it again.
    fn unload(&self, py: Python<'_>) {
        py.detach(|| self.0.unload());
    }
}

/// A model that reads a question and a passage together and says how well the passage answers it, usable as the reranker
/// of a memoryd store.
///
/// The arguments are those of :class:`LocalEmbedder`. Raises :class:`WrongKindError` for a model that makes vectors.
#[pyclass(frozen, module = "memoryd_models")]
pub struct LocalReranker(memoryd_models::LocalReranker);

#[pymethods]
impl LocalReranker {
    #[new]
    #[pyo3(signature = (model, folder = None, *, threads = None, idle = IDLE))]
    fn new(
        py: Python<'_>,
        model: Named,
        folder: Option<PathBuf>,
        threads: Option<usize>,
        idle: Option<f64>,
    ) -> PyResult<Self> {
        let settings = settings(threads, idle)?;
        detached(py, || {
            memoryd_models::LocalReranker::new(&folder::open(folder)?, model.0, settings)
        })
        .map(Self)
    }

    /// A score for each passage, in the same order; higher is better. Raises :class:`ModelFileError` when a file of
    /// the model cannot be read or is not the one that was downloaded, and :class:`ModelRuntimeError` when the
    /// model cannot be loaded or run.
    #[pyo3(signature = (question, passages, /))]
    fn __call__(
        &self,
        py: Python<'_>,
        question: &str,
        passages: Vec<String>,
    ) -> PyResult<Vec<f64>> {
        detached(py, || self.0.score(question, &passages))
    }

    /// Whether the model is in memory. False while it is still being loaded.
    fn is_loaded(&self) -> bool {
        self.0.is_loaded()
    }

    /// Lets go of the model now instead of after ``idle``. The next call loads it again.
    fn unload(&self, py: Python<'_>) {
        py.detach(|| self.0.unload());
    }
}
