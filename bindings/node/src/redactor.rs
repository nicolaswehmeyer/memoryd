//! A JavaScript function as redaction hook.

use std::borrow::Cow;
use std::sync::mpsc;

use memoryd::{RedactError, Redactor};
use napi::Status;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};

use crate::value::Returned;

/// Weak, so that an open store does not keep the process running.
pub type RedactFunction = ThreadsafeFunction<String, Returned, String, Status, false, true>;

pub struct JsRedactor(pub RedactFunction);

impl Redactor for JsRedactor {
    /// Waits for the JavaScript thread, so it must not run on it.
    fn redact<'a>(&self, text: &'a str) -> Result<Cow<'a, str>, RedactError> {
        let (sender, receiver) = mpsc::channel();
        // When the environment shuts down the call is dropped and the sender with it, so the status adds nothing.
        self.0.call_with_return_value(
            text.to_owned(),
            ThreadsafeFunctionCallMode::NonBlocking,
            move |result, _| {
                // Nobody is waiting any more when the environment is shutting down.
                let _ = sender.send(result);
                Ok(())
            },
        );
        match receiver.recv() {
            Ok(Ok(Returned(Some(redacted)))) => Ok(Cow::Owned(redacted)),
            Ok(Ok(Returned(None))) => Err("the function did not return a string".into()),
            // What the function threw. It reaches the caller unchanged.
            Ok(Err(thrown)) => Err(Box::new(thrown)),
            Err(_) => Err("the function is gone".into()),
        }
    }
}
