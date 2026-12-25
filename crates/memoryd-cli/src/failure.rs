use std::io;
use std::process::ExitCode;

use memoryd::{Error, Missing};

/// Why a command ended early.
pub enum Failure {
    /// The arguments do not make sense together.
    Usage(String),
    /// Anything else, as a sentence for the user.
    Failed(String),
    /// Whoever read the output has seen enough, as in `memoryd sources | head`.
    OutputClosed,
}

impl Failure {
    /// Prints the reason on one line and returns the exit code.
    pub fn report(self) -> ExitCode {
        let (reason, code) = match self {
            Self::Usage(reason) => (reason, 2),
            Self::Failed(reason) => (reason, 1),
            Self::OutputClosed => return ExitCode::SUCCESS,
        };
        warn(&reason);
        ExitCode::from(code)
    }

    /// What clap says about the arguments, without the usage that follows it.
    pub fn arguments(error: &clap::Error) -> Self {
        let text = error.render().to_string();
        let reason = text.split("\n\nUsage:").next().unwrap_or_default();
        let reason = reason.split("\n\nFor more").next().unwrap_or_default();
        let reason = reason.strip_prefix("error: ").unwrap_or(reason);
        Self::Usage(format!("{reason}; see --help"))
    }

    /// An error about the file or stream `name`.
    pub fn file(name: impl std::fmt::Display, error: &io::Error) -> Self {
        Self::Failed(format!("{name}: {error}"))
    }
}

/// Prints a message on one line of stderr.
pub fn warn(message: &str) {
    let line: Vec<&str> = message.split_whitespace().collect();
    eprintln!("memoryd: {}", line.join(" "));
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let hint = match &error {
            Error::Io(cause) if cause.kind() == io::ErrorKind::BrokenPipe => {
                return Self::OutputClosed;
            }
            Error::NotFound(Missing::Entity(_)) => "; `memoryd entity find` finds ids",
            Error::NotFound(Missing::Source(_)) => "; `memoryd sources` lists the ids",
            Error::NotFound(_) => {
                "; it was replaced or deleted, search again for a current reference"
            }
            Error::InvalidInput { field, .. } if field == "query.mode" => {
                "; `memoryd typeahead on` does that"
            }
            Error::NeedsUpgrade { .. } => {
                "; every other command does that, such as `memoryd stats`, and older versions cannot read it afterwards"
            }
            Error::NotEmpty(_) => "; import into a new file with --store",
            Error::NotAStore(_) => "; choose another file with --store",
            Error::SourceKindMismatch { .. } => "; use another id, or delete that source first",
            _ => "",
        };
        Self::Failed(describe(&error) + hint)
    }
}

/// The error and, where the caller can do something about it, what to do.
pub fn describe(error: &Error) -> String {
    let hint = match error {
        Error::InvalidReference(_) => {
            "; expected doc:<source>#<n>, turn:<source>#<n> or entity:<id>"
        }
        Error::Busy => "; try again when it has finished",
        _ => "",
    };
    error.to_string() + hint
}
