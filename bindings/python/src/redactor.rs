//! A Python function as redaction hook.

use std::borrow::Cow;

use memoryd::{RedactError, Redactor};
use pyo3::prelude::*;

pub struct PyRedactor(pub Py<PyAny>);

impl Redactor for PyRedactor {
    fn redact<'a>(&self, text: &'a str) -> Result<Cow<'a, str>, RedactError> {
        Python::attach(|py| {
            // What the function raises reaches the caller unchanged.
            let returned = self.0.call1(py, (text,))?;
            match returned.extract(py) {
                Ok(redacted) => Ok(Cow::Owned(redacted)),
                Err(_) => Err("the function did not return a string".into()),
            }
        })
    }
}
