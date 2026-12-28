use clap::ValueEnum;
use serde::Deserialize;
use tracing_subscriber::filter::LevelFilter;

use super::defaults;

/// How much the binary logs on its error output, from nothing to every detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LogLevel {
    /// Nothing.
    Off,
    /// Failures only.
    Error,
    /// Failures and warnings, such as an endpoint record that could not be removed.
    Warn,
    /// The above and the main steps of a run.
    Info,
    /// The above and the settings and the steps in detail.
    Debug,
    /// Everything.
    Trace,
}

impl Default for LogLevel {
    fn default() -> Self {
        defaults::log_level()
    }
}

impl LogLevel {
    /// The filter the logging subscriber applies.
    pub(crate) const fn filter(self) -> LevelFilter {
        match self {
            Self::Off => LevelFilter::OFF,
            Self::Error => LevelFilter::ERROR,
            Self::Warn => LevelFilter::WARN,
            Self::Info => LevelFilter::INFO,
            Self::Debug => LevelFilter::DEBUG,
            Self::Trace => LevelFilter::TRACE,
        }
    }
}
