//! Failures and the JavaScript class they are thrown as.

use std::fmt;

use napi::bindgen_prelude::{FnArgs, Function, FunctionRef, Unknown};
use napi::{Env, Status};
use napi_derive::napi;
use serde_json::{Value, json};

type ErrorArguments = FnArgs<(&'static str, String, Value)>;
type ErrorClass = FunctionRef<ErrorArguments, Unknown<'static>>;

/// What goes wrong in the library, or before it is called.
pub enum Error {
    InvalidInput { field: &'static str, reason: String },
    Library(memoryd_models::Error),
}

impl From<memoryd_models::Error> for Error {
    fn from(error: memoryd_models::Error) -> Self {
        Self::Library(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput { field, reason } => write!(f, "invalid {field}: {reason}"),
            Self::Library(error) => error.fmt(f),
        }
    }
}

/// Hands over the class that `index.js` defines, because Node-API cannot create a subclass of `Error`.
#[napi(skip_typescript)]
pub fn register_error_class(
    env: Env,
    class: Function<ErrorArguments, Unknown<'static>>,
) -> napi::Result<()> {
    env.set_instance_data::<ErrorClass, (), _>(class.create_ref()?, (), |_| ())
}

/// What a failed call throws. Only on the JavaScript thread.
pub fn thrown(error: &Error, env: &Env) -> napi::Error {
    instance(env, error).unwrap_or_else(|error| error)
}

fn instance(env: &Env, error: &Error) -> napi::Result<napi::Error> {
    let message = error.to_string();
    let (code, details) = describe(error);
    let class = env
        .get_instance_data::<ErrorClass>()?
        .ok_or_else(|| napi::Error::new(Status::GenericFailure, message.clone()))?;
    let error = class
        .borrow_back(env)?
        .new_instance((code, message, details).into())?;
    Ok(error.into())
}

fn describe(error: &Error) -> (&'static str, Value) {
    use memoryd_models::Error as Library;

    let error = match error {
        Error::InvalidInput { field, reason } => {
            return ("INVALID_INPUT", json!({ "field": field, "reason": reason }));
        }
        Error::Library(error) => error,
    };
    match error {
        Library::Missing { model, folder } => {
            let folder = folder.to_string_lossy();
            (
                "MISSING",
                json!({ "model": model.name(), "folder": folder }),
            )
        }
        Library::NoFolder => ("NO_FOLDER", json!({})),
        Library::WrongKind { model, wanted } => (
            "WRONG_KIND",
            json!({ "model": model.name(), "wanted": wanted }),
        ),
        Library::File { place, reason } => ("FILE", json!({ "place": place, "reason": reason })),
        Library::Runtime(_) => ("RUNTIME", json!({})),
        _ => ("UNKNOWN", json!({})),
    }
}
