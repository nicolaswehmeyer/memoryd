//! Library errors as the exceptions of `memoryd._errors`.

use std::borrow::Cow;

use memoryd::{Error, Missing, StorageErrorKind};
use pyo3::prelude::*;

/// The exception for an error. What a function or a file object of the caller has raised stays as it is.
pub fn exception(py: Python<'_>, error: Error) -> PyErr {
    let error = match error {
        Error::Io(error) => match error.downcast::<PyErr>() {
            Ok(raised) => return raised,
            Err(error) => Error::Io(error),
        },
        Error::Redaction(error) => match error.downcast::<PyErr>() {
            Ok(raised) => return *raised,
            Err(error) => Error::Redaction(error),
        },
        Error::Model(error) => match error.downcast::<PyErr>() {
            Ok(raised) => return *raised,
            Err(error) => Error::Model(error),
        },
        error => error,
    };
    match describe(py, &error) {
        Ok(exception) => PyErr::from_value(exception),
        Err(error) => error,
    }
}

pub fn invalid(
    py: Python<'_>,
    field: impl Into<Cow<'static, str>>,
    reason: impl Into<String>,
) -> PyErr {
    let (field, reason) = (field.into(), reason.into());
    exception(py, Error::InvalidInput { field, reason })
}

fn new<'py>(py: Python<'py>, class: &str, message: String) -> PyResult<Bound<'py, PyAny>> {
    py.import("memoryd._errors")?
        .getattr(class)?
        .call1((message,))
}

fn describe<'py>(py: Python<'py>, error: &Error) -> PyResult<Bound<'py, PyAny>> {
    let message = error.to_string();
    let new = |class| new(py, class, message);
    let exception = match error {
        Error::NotFound(missing) => {
            let exception = new("NotFoundError")?;
            describe_missing(&exception, missing)?;
            exception
        }
        Error::InvalidInput { field, reason } => {
            let exception = new("InvalidInputError")?;
            exception.setattr("field", field.as_ref())?;
            exception.setattr("reason", reason)?;
            exception
        }
        Error::InvalidReference(reference) => {
            let exception = new("InvalidReferenceError")?;
            exception.setattr("reference", reference)?;
            exception
        }
        Error::SourceKindMismatch {
            id,
            expected,
            actual,
        } => {
            let exception = new("SourceKindMismatchError")?;
            exception.setattr("id", id)?;
            exception.setattr("expected", expected.to_string())?;
            exception.setattr("actual", actual.to_string())?;
            exception
        }
        Error::ModelMismatch { stored, given } => {
            let exception = new("ModelMismatchError")?;
            exception.setattr("stored", stored)?;
            exception.setattr("given", given)?;
            exception
        }
        Error::DimensionMismatch { expected, given } => {
            let exception = new("DimensionMismatchError")?;
            exception.setattr("expected", expected)?;
            exception.setattr("given", given)?;
            exception
        }
        Error::NotAStore(path) => {
            let exception = new("NotAStoreError")?;
            exception.setattr("path", path.as_os_str())?;
            exception
        }
        Error::NewerSchema { found, supported } => {
            let exception = new("NewerSchemaError")?;
            exception.setattr("found", found)?;
            exception.setattr("supported", supported)?;
            exception
        }
        Error::NeedsUpgrade { found, supported } => {
            let exception = new("NeedsUpgradeError")?;
            exception.setattr("found", found)?;
            exception.setattr("supported", supported)?;
            exception
        }
        Error::NotEmpty(path) => {
            let exception = new("NotEmptyError")?;
            exception.setattr("path", path.as_os_str())?;
            exception
        }
        Error::Import { line, reason } => {
            let exception = new("ImportFailedError")?;
            exception.setattr("line", line)?;
            exception.setattr("reason", reason)?;
            exception
        }
        Error::Busy => new("BusyError")?,
        Error::Closed => new("ClosedError")?,
        Error::CloseInCall => new("CloseInCallError")?,
        Error::Io(_) => new("TransferError")?,
        Error::Redaction(_) => new("RedactionError")?,
        Error::Model(_) => new("ModelError")?,
        Error::Storage(error) => {
            let exception = new("StorageError")?;
            exception.setattr("kind", kind_name(error.kind()))?;
            exception.setattr("path", error.path().map(|path| path.as_os_str()))?;
            exception
        }
        _ => new("MemorydError")?,
    };
    Ok(exception)
}

fn describe_missing(exception: &Bound<'_, PyAny>, missing: &Missing) -> PyResult<()> {
    match missing {
        Missing::Source(id) => {
            exception.setattr("kind", "source")?;
            exception.setattr("id", id)
        }
        Missing::Item(reference) => {
            exception.setattr("kind", "item")?;
            exception.setattr("reference", reference.to_string())
        }
        Missing::Part { reference, part } => {
            exception.setattr("kind", "part")?;
            exception.setattr("reference", reference.to_string())?;
            exception.setattr("part", part)
        }
        Missing::Key { conversation, key } => {
            exception.setattr("kind", "key")?;
            exception.setattr("conversation", conversation)?;
            exception.setattr("key", key)
        }
        Missing::Entity(id) => {
            exception.setattr("kind", "entity")?;
            exception.setattr("id", id)
        }
        Missing::Observation { subject, relation } => {
            exception.setattr("kind", "observation")?;
            exception.setattr("subject", subject)?;
            exception.setattr("relation", relation)
        }
        _ => Ok(()),
    }
}

fn kind_name(kind: StorageErrorKind) -> &'static str {
    match kind {
        StorageErrorKind::Full => "full",
        StorageErrorKind::ReadOnly => "read_only",
        StorageErrorKind::CannotOpen => "cannot_open",
        StorageErrorKind::Corrupt => "corrupt",
        StorageErrorKind::Io => "io",
        _ => "other",
    }
}
