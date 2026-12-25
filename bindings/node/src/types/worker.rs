use memoryd::{Error, Result};
use napi_derive::napi;

use super::milliseconds;

/// When an `EmbeddingWorker` works. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
#[derive(Default)]
pub struct WorkerOptions {
    /// How long it waits after a write for more of them, in milliseconds, so that a few turns in a row are embedded
    /// together. 200 by default.
    pub delay: Option<f64>,
    /// How often it looks for text that another process has stored, in milliseconds, and the first pause after a
    /// failure, which then doubles up to a minute. 5000 by default. Less than 10 counts as that much.
    pub interval: Option<f64>,
}

impl TryFrom<WorkerOptions> for memoryd::WorkerOptions {
    type Error = Error;

    fn try_from(options: WorkerOptions) -> Result<Self> {
        let mut converted = Self::default();
        if let Some(delay) = options.delay {
            converted.delay = milliseconds("delay", delay)?;
        }
        if let Some(interval) = options.interval {
            converted.interval = milliseconds("interval", interval)?;
        }
        Ok(converted)
    }
}

/// What an `EmbeddingWorker` has done.
#[napi(object, object_from_js = false)]
pub struct WorkerStatus {
    /// Passages that got a vector.
    pub embedded: f64,
    /// Whether nothing was pending when it last looked, and nothing was written since.
    pub is_idle: bool,
    /// Why the last attempt failed; missing when it did not. The worker tries again by itself.
    pub last_error: Option<String>,
}

impl From<memoryd::WorkerStatus> for WorkerStatus {
    fn from(status: memoryd::WorkerStatus) -> Self {
        Self {
            embedded: status.embedded as f64,
            is_idle: status.is_idle,
            last_error: status.last_error,
        }
    }
}
