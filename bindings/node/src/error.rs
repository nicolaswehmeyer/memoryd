//! Failures and the JavaScript class they are thrown as.

use memoryd::{Error, Missing, StorageError, StorageErrorKind};
use napi::bindgen_prelude::{FnArgs, Function, FunctionRef, Unknown};
use napi::{Env, Status};
use napi_derive::napi;
use serde_json::{Value, json};

type ErrorArguments = FnArgs<(&'static str, String, Value)>;
type ErrorClass = FunctionRef<ErrorArguments, Unknown<'static>>;

/// Hands over the class that `index.js` defines, because Node-API cannot create a subclass of `Error`.
#[napi(skip_typescript)]
pub fn register_error_class(
    env: Env,
    class: Function<ErrorArguments, Unknown<'static>>,
) -> napi::Result<()> {
    env.set_instance_data::<ErrorClass, (), _>(class.create_ref()?, (), |_| ())
}

/// What a failed call throws. Only on the JavaScript thread.
pub fn thrown(error: Error, env: &Env) -> napi::Error {
    let error = match error {
        Error::Redaction(cause) => match cause.downcast::<napi::Error>() {
            Ok(thrown) => return *thrown,
            Err(cause) => Error::Redaction(cause),
        },
        Error::Model(cause) => match cause.downcast::<napi::Error>() {
            Ok(thrown) => return *thrown,
            Err(cause) => Error::Model(cause),
        },
        error => error,
    };
    let (code, message, details) = describe(&error);
    instance(env, code, message, details).unwrap_or_else(|error| error)
}

fn instance(
    env: &Env,
    code: &'static str,
    message: String,
    details: Value,
) -> napi::Result<napi::Error> {
    let class = env
        .get_instance_data::<ErrorClass>()?
        .ok_or_else(|| napi::Error::new(Status::GenericFailure, message.clone()))?;
    let error = class
        .borrow_back(env)?
        .new_instance((code, message, details).into())?;
    Ok(error.into())
}

fn describe(error: &Error) -> (&'static str, String, Value) {
    let (code, details) = match error {
        Error::NotFound(missing) => ("NOT_FOUND", describe_missing(missing)),
        Error::InvalidInput { field, reason } => {
            let field = camel_case(field);
            let message = format!("invalid {field}: {reason}");
            let details = json!({ "field": field, "reason": reason });
            return ("INVALID_INPUT", message, details);
        }
        Error::InvalidReference(reference) => {
            ("INVALID_REFERENCE", json!({ "reference": reference }))
        }
        Error::SourceKindMismatch {
            id,
            expected,
            actual,
        } => (
            "SOURCE_KIND_MISMATCH",
            json!({ "id": id, "expected": expected, "actual": actual }),
        ),
        Error::ModelMismatch { stored, given } => (
            "MODEL_MISMATCH",
            json!({ "stored": stored, "given": given }),
        ),
        Error::DimensionMismatch { expected, given } => (
            "DIMENSION_MISMATCH",
            json!({ "expected": expected, "given": given }),
        ),
        Error::Redaction(_) => ("REDACTION", json!({})),
        Error::Model(_) => ("MODEL", json!({})),
        Error::NotAStore(path) => ("NOT_A_STORE", json!({ "path": path.to_string_lossy() })),
        Error::NewerSchema { found, supported } => (
            "NEWER_SCHEMA",
            json!({ "found": found, "supported": supported }),
        ),
        Error::NeedsUpgrade { found, supported } => (
            "NEEDS_UPGRADE",
            json!({ "found": found, "supported": supported }),
        ),
        Error::NotEmpty(path) => ("NOT_EMPTY", json!({ "path": path.to_string_lossy() })),
        Error::Import { line, reason } => ("IMPORT", json!({ "line": line, "reason": reason })),
        Error::Busy => ("BUSY", json!({})),
        Error::Closed => ("CLOSED", json!({})),
        Error::CloseInCall => ("CLOSE_IN_CALL", json!({})),
        Error::Io(_) => ("IO", json!({})),
        Error::Storage(error) => ("STORAGE", describe_storage(error)),
        _ => ("UNKNOWN", json!({})),
    };
    (code, error.to_string(), details)
}

fn describe_missing(missing: &Missing) -> Value {
    match missing {
        Missing::Source(id) => json!({ "kind": "source", "id": id }),
        Missing::Item(reference) => json!({ "kind": "item", "reference": reference }),
        Missing::Part { reference, part } => {
            json!({ "kind": "part", "reference": reference, "part": part })
        }
        Missing::Key { conversation, key } => {
            json!({ "kind": "key", "conversation": conversation, "key": key })
        }
        Missing::Entity(id) => json!({ "kind": "entity", "id": id }),
        Missing::Observation { subject, relation } => {
            json!({ "kind": "observation", "subject": subject, "relation": relation })
        }
        _ => json!({}),
    }
}

fn describe_storage(error: &StorageError) -> Value {
    let kind = match error.kind() {
        StorageErrorKind::Full => "full",
        StorageErrorKind::ReadOnly => "readOnly",
        StorageErrorKind::CannotOpen => "cannotOpen",
        StorageErrorKind::Corrupt => "corrupt",
        StorageErrorKind::Io => "io",
        _ => "other",
    };
    match error.path() {
        Some(path) => json!({ "kind": kind, "path": path.to_string_lossy() }),
        None => json!({ "kind": kind }),
    }
}

/// `query.min_evidence` is `query.minEvidence` in JavaScript.
fn camel_case(path: &str) -> String {
    let mut words = path.split('_');
    let mut name = words.next().unwrap_or_default().to_owned();
    for word in words {
        let mut letters = word.chars();
        name.extend(letters.next().map(|letter| letter.to_ascii_uppercase()));
        name.push_str(letters.as_str());
    }
    name
}
