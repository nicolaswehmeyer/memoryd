//! The defaults of the library, so that the dataclasses do not repeat them.

use memoryd::{ChannelWeights, Fusion, NeighborQuery, Options, Query};
use pyo3::prelude::*;
use serde_json::json;

use crate::output::ToPython;

/// The defaults as they are in JSON.
#[pyfunction]
pub fn defaults(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let options = Options::default();
    json!({
        "languages": options.languages,
        "busy_timeout": options.busy_timeout.as_secs_f64(),
        "tuning": options.tuning,
        "query": Query::default(),
        "fusion_k": Fusion::DEFAULT_K,
        "channel_weights": ChannelWeights::DEFAULT,
        "max_limit": Query::MAX_LIMIT,
        "neighbor_query": NeighborQuery::default(),
    })
    .to_python(py)
}
