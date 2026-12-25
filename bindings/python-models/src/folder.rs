//! Where the models are, and how they get there.

use std::path::PathBuf;

use memoryd_models::{Model, ModelFolder};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::error::detached;

/// A model given by its name.
pub struct Named(pub Model);

impl Named {
    pub const DEFAULT: Self = Self(Model::DEFAULT);
}

impl<'py> FromPyObject<'_, 'py> for Named {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        let name: String = value.extract()?;
        Model::from_name(&name).map(Self).ok_or_else(|| {
            let known = Model::ALL.map(Model::name).join(", ");
            PyValueError::new_err(format!("there is no model {name:?}, only {known}"))
        })
    }
}

/// The folder of the caller, or that of the user.
pub fn open(folder: Option<PathBuf>) -> memoryd_models::Result<ModelFolder> {
    folder.map_or_else(ModelFolder::of_user, |folder| Ok(ModelFolder::new(folder)))
}

/// Downloads what is missing of a model from huggingface.co and compares the checksums.
///
/// Without ``model`` it is ``compact``, 164 MB, which knows a hundred languages.
///
/// Nothing else in this package uses the network. Without ``folder`` the files go to ``memoryd/models`` in the cache
/// folder of the user, which the command line tool of memoryd uses as well. Raises :class:`ModelFileError` when a file
/// cannot be fetched, is not the expected one, or cannot be written. What was complete before stays.
///
/// Other threads go on meanwhile. Ctrl-C has an effect only after the download.
#[pyfunction]
#[pyo3(signature = (model = Named::DEFAULT, folder = None))]
pub fn download(py: Python<'_>, model: Named, folder: Option<PathBuf>) -> PyResult<()> {
    detached(py, || open(folder)?.download(model.0))
}

/// Whether every file of a model is there in its full size.
#[pyfunction]
#[pyo3(signature = (model, folder = None))]
pub fn has(py: Python<'_>, model: Named, folder: Option<PathBuf>) -> PyResult<bool> {
    detached(py, || Ok(open(folder)?.has(model.0)))
}
