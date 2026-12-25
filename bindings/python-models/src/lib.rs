//! Python bindings of memoryd-models: conversion of values and errors, nothing else.
//!
//! The types and exceptions are plain Python, see `python/memoryd_models`.

mod error;
mod folder;
mod model;
mod recipe;

use pyo3::prelude::pymodule;

/// A model that was let go leaves the process this way.
#[global_allocator]
static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;

#[pymodule]
mod _native {
    #[pymodule_export]
    use super::model::{LocalEmbedder, LocalReranker};

    #[pymodule_export]
    use super::folder::{download, has};

    #[pymodule_export]
    use super::recipe::models;
}
