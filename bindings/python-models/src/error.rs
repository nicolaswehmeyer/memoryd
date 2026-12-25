//! Errors of the crate as the exceptions of `memoryd_models._errors`.

use memoryd_models::Error;
use pyo3::prelude::*;

/// Runs a call of the crate while other Python threads continue.
pub fn detached<T: Send>(
    py: Python<'_>,
    call: impl FnOnce() -> memoryd_models::Result<T> + Send,
) -> PyResult<T> {
    py.detach(call)
        .map_err(|error| describe(py, &error).map_or_else(|failure| failure, PyErr::from_value))
}

fn describe<'py>(py: Python<'py>, error: &Error) -> PyResult<Bound<'py, PyAny>> {
    let new = |class| {
        py.import("memoryd_models._errors")?
            .getattr(class)?
            .call1((error.to_string(),))
    };
    let exception = match error {
        Error::Missing { model, folder } => {
            let exception = new("ModelNotFoundError")?;
            exception.setattr("model", model.name())?;
            exception.setattr("folder", folder.as_os_str())?;
            exception
        }
        Error::NoFolder => new("NoFolderError")?,
        Error::WrongKind { model, wanted } => {
            let exception = new("WrongKindError")?;
            exception.setattr("model", model.name())?;
            exception.setattr("wanted", wanted)?;
            exception
        }
        Error::File { place, reason } => {
            let exception = new("ModelFileError")?;
            exception.setattr("place", place)?;
            exception.setattr("reason", reason)?;
            exception
        }
        Error::Runtime(_) => new("ModelRuntimeError")?,
        _ => new("MemorydModelsError")?,
    };
    Ok(exception)
}
