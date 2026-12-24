use std::io::{self, Write};

use clap::Args;
use serde::Serialize;

use crate::failure::Failure;

/// Where results go: text for people, or JSON for programs.
#[derive(Args, Clone, Copy)]
pub struct Output {
    /// Print JSON: one document, or one per line for lists
    #[arg(long, global = true, display_order = 101)]
    json: bool,
}

impl Output {
    /// Prints a single result.
    pub fn one<T: Serialize>(
        self,
        value: &T,
        text: impl FnOnce(&T) -> String,
    ) -> Result<(), Failure> {
        if self.json {
            json_lines(std::slice::from_ref(value))
        } else {
            print(&text(value))
        }
    }

    /// Reports one of several writes. The others go on when nobody reads the reports any more.
    pub fn step<T: Serialize>(
        self,
        value: &T,
        text: impl FnOnce(&T) -> String,
    ) -> Result<(), Failure> {
        match self.one(value, text) {
            Err(Failure::OutputClosed) => Ok(()),
            result => result,
        }
    }

    /// Prints a list. An empty list prints nothing.
    pub fn list<T: Serialize>(
        self,
        values: &[T],
        text: impl FnOnce(&[T]) -> String,
    ) -> Result<(), Failure> {
        if self.json {
            json_lines(values)
        } else {
            print(&text(values))
        }
    }
}

fn json_lines<T: Serialize>(values: &[T]) -> Result<(), Failure> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for value in values {
        serde_json::to_writer(&mut stdout, value).map_err(|error| closed(&error.into()))?;
        writeln!(stdout).map_err(|error| closed(&error))?;
    }
    stdout.flush().map_err(|error| closed(&error))
}

fn print(text: &str) -> Result<(), Failure> {
    let mut stdout = anstream::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|error| closed(&error))
}

fn closed(error: &io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::BrokenPipe => Failure::OutputClosed,
        _ => Failure::file("stdout", error),
    }
}
