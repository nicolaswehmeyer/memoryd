//! Python bindings of memoryd: conversion of values and errors, nothing else.
//!
//! The types and exceptions are plain Python, see `python/memoryd`.

mod defaults;
mod error;
mod federation;
mod file;
mod input;
mod model;
mod output;
mod redactor;
mod store;
mod time;
mod worker;

use pyo3::prelude::pymodule;

#[pymodule]
mod _native {
    use pyo3::prelude::*;

    #[pymodule_export]
    use super::store::Store;

    #[pymodule_export]
    use super::federation::Federation;

    #[pymodule_export]
    use super::worker::EmbeddingWorker;

    #[pymodule_export]
    use super::defaults::{context_limit, defaults};

    #[pymodule_init]
    fn init(module: &Bound<'_, PyModule>) -> PyResult<()> {
        super::worker::stop_at_exit(module.py())
    }
}
