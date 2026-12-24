//! Binary file objects of Python as reader and writer.

use std::io::{self, Read, Write};

use pyo3::prelude::*;
use pyo3::types::PyBytes;

pub struct PyFile(pub Py<PyAny>);

impl Read for PyFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        Python::attach(|py| {
            let data = self.0.bind(py).call_method1("read", (buffer.len(),))?;
            let data = data.cast::<PyBytes>()?.as_bytes();
            buffer
                .get_mut(..data.len())
                .ok_or_else(|| {
                    pyo3::exceptions::PyValueError::new_err("read() returned too many bytes")
                })?
                .copy_from_slice(data);
            Ok(data.len())
        })
        .map_err(io::Error::other::<PyErr>)
    }
}

impl Write for PyFile {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Python::attach(|py| {
            let written = self
                .0
                .bind(py)
                .call_method1("write", (PyBytes::new(py, data),))?;
            // Only unbuffered files write less than asked for, and they say so.
            Ok(written.extract::<Option<usize>>()?.unwrap_or(data.len()))
        })
        .map_err(io::Error::other::<PyErr>)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
