//! Node.js bindings of memoryd-models: conversion of values and errors, nothing else.

mod call;
mod embedder;
mod error;
mod folder;
mod reranker;
mod types;

/// A model that was let go leaves the process this way.
#[global_allocator]
static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;
