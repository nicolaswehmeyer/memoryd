use std::num::NonZero;
use std::thread;
use std::time::Duration;

/// More threads get in each other's way.
const MAX_THREADS: usize = 16;

/// How much of the machine a model may use.
///
/// ```
/// use std::time::Duration;
/// use memoryd_models::Settings;
///
/// let settings = Settings::default().threads(2).idle(Some(Duration::from_secs(60)));
/// assert_eq!(settings.threads, 2);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Settings {
    /// Most threads at a time, from 1 to 16. A batch is divided among them, one text for each. By default half of the
    /// processors and at most 4, so that an application stays responsive.
    pub threads: usize,
    /// How long a model stays in memory after its last use. `None`: until it is dropped. Five minutes by default.
    pub idle: Option<Duration>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threads: (cores() / 2).clamp(1, 4),
            idle: Some(Self::DEFAULT_IDLE),
        }
    }
}

impl Settings {
    /// The [`idle`](Self::idle) of [`Settings::default`].
    pub const DEFAULT_IDLE: Duration = Duration::from_secs(5 * 60);

    /// For a process that has nothing else to do, such as a server: up to 16 threads, and the model stays loaded.
    pub fn dedicated() -> Self {
        Self {
            threads: cores().min(MAX_THREADS),
            idle: None,
        }
    }

    /// Sets [`threads`](Self::threads), brought into its range.
    pub fn threads(mut self, threads: usize) -> Self {
        self.threads = threads.clamp(1, MAX_THREADS);
        self
    }

    /// Sets [`idle`](Self::idle).
    pub fn idle(mut self, idle: Option<Duration>) -> Self {
        self.idle = idle;
        self
    }
}

fn cores() -> usize {
    thread::available_parallelism().map_or(1, NonZero::get)
}
