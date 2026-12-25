//! Python bindings of memoryd-models: conversion of values and errors, nothing else.
//!
//! The types and exceptions are plain Python, see `python/memoryd_models`.

mod error;
mod folder;
mod model;
mod recipe;

use pyo3::prelude::pymodule;

#[pymodule]
mod _native {
    #[pymodule_export]
    use super::model::{LocalEmbedder, LocalReranker};

    #[pymodule_export]
    use super::folder::{download, has};

    #[pymodule_export]
    use super::recipe::models;
}
