//! The defaults of the library, so that the dataclasses do not repeat them.

use memoryd::{ChannelWeights, Fusion, NeighborQuery, Options, Query, Rendering, WorkerOptions};
use pyo3::prelude::*;
use serde_json::json;

use crate::input::FromPython;
use crate::output::ToPython;

/// The defaults as they are in JSON.
#[pyfunction]
pub fn defaults(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let options = Options::default();
    let worker = WorkerOptions::default();
    json!({
        "languages": options.languages,
        "busy_timeout": options.busy_timeout.as_secs_f64(),
        "tuning": options.tuning,
        "query": Query::default(),
        "fusion_k": Fusion::DEFAULT_K,
        "channel_weights": ChannelWeights::DEFAULT,
        "max_limit": Query::MAX_LIMIT,
        "max_phrasings": Query::MAX_PHRASINGS,
        "rendering": Rendering::default(),
        "neighbor_query": NeighborQuery::default(),
        "worker": {"delay": worker.delay.as_secs_f64(), "interval": worker.interval.as_secs_f64()},
    })
    .to_python(py)
}

/// The limit of `Query.for_context`, which is a method of the dataclass.
#[pyfunction]
pub fn context_limit(query: &Bound<'_, PyAny>) -> PyResult<Option<usize>> {
    Ok(Query::from_python(query, "query")?.for_context().limit)
}
