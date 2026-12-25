//! Models of the caller as Python objects and functions.

use memoryd::{Embedder, ModelError, Reranker};
use pyo3::prelude::*;

use crate::input::{FromPython, Vec32};

pub struct PyEmbedder {
    model: String,
    min_similarity: Option<f64>,
    embedder: Py<PyAny>,
}

impl FromPython for PyEmbedder {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        let similarity = value.getattr_opt("min_similarity")?;
        Ok(Self {
            model: value.getattr("model")?.extract()?,
            min_similarity: similarity
                .map(|value| value.extract())
                .transpose()?
                .flatten(),
            embedder: value.clone().unbind(),
        })
    }
}

// What a model raises reaches the caller unchanged, and so does the exception for an answer of the wrong type.

impl Embedder for PyEmbedder {
    fn model(&self) -> &str {
        &self.model
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        let vectors: Vec<Vec32> = Python::attach(|py| {
            let returned = self
                .embedder
                .bind(py)
                .call_method1("embed_passages", (texts,))?;
            FromPython::from_python(&returned, "vector.vector")
        })?;
        Ok(vectors.into_iter().map(|vector| vector.0).collect())
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        let vector = Python::attach(|py| {
            let returned = self
                .embedder
                .bind(py)
                .call_method1("embed_query", (text,))?;
            Vec32::from_python(&returned, "query.vector")
        })?;
        Ok(vector.0)
    }

    fn min_similarity(&self) -> Option<f64> {
        self.min_similarity
    }
}

pub struct PyReranker(pub Py<PyAny>);

impl Reranker for PyReranker {
    fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        Ok(Python::attach(|py| {
            let returned = self.0.bind(py).call1((query, passages))?;
            Vec::from_python(&returned, "scores")
        })?)
    }
}
