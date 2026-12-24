//! Python bindings of memoryd: conversion of values and errors, nothing else.
//!
//! The types and exceptions are plain Python, see `python/memoryd`.

mod defaults;
mod error;
mod file;
mod input;
mod model;
mod open;
mod output;
mod redactor;
mod store;
mod time;

use pyo3::prelude::pymodule;

#[pymodule]
mod _native {
    #[pymodule_export]
    use super::store::Store;

    #[pymodule_export]
    use super::defaults::{context_limit, defaults};
}
