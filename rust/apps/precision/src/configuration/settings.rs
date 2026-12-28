use std::path::{Path, PathBuf};

use clap::ArgMatches;
use precision_resource_bounds::{
    IntoEnumIterator as _, ResourceBound, ResourceBounds, ResponseSizeAdvisory,
};

use super::configuration_file::ConfigurationFile;
use super::log_level::LogLevel;
use super::setting_source::SettingSource;
use crate::constants::{LOG_LEVEL_ARGUMENT, LOG_LEVEL_KEY};
use crate::error::ApplicationError;

/// Resolved resource limits, log level and their configuration sources.
///
/// Precedence: command line, environment, user file, built-in defaults.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    bounds: ResourceBounds,
    log_level: LogLevel,
    file: Option<PathBuf>,
    origins: Vec<(&'static str, SettingSource)>,
}

impl Default for Settings {
    /// The built-in defaults, read from no file.
    fn default() -> Self {
        Self {
            bounds: ResourceBounds::default(),
            log_level: LogLevel::default(),
            file: None,
            origins: Vec::new(),
        }
    }
}

impl Settings {
    /// Resolves command-line and environment values over the file and built-in defaults.
    ///
    /// `explicit_file` selects a file; otherwise the user's configuration path applies.
    ///
    /// # Errors
    ///
    /// The errors of reading the configuration file.
    pub(crate) fn resolve(
        matches: &ArgMatches,
        log_level: Option<LogLevel>,
        explicit_file: Option<&Path>,
    ) -> Result<Self, ApplicationError> {
        let loaded = ConfigurationFile::load(explicit_file)?;
        let mut origins = Vec::new();
        let mut limit = |bound: ResourceBound| {
            let (value, source) = match matches.get_one::<u64>(bound.name()) {
                Some(value) => (
                    Some(*value),
                    SettingSource::of_argument(matches.value_source(bound.name()))
                        .unwrap_or(SettingSource::Flag),
                ),
                None => match loaded.file.bound(bound) {
                    Some(value) => (Some(value), SettingSource::File),
                    None => (None, SettingSource::Default),
                },
            };
            if source != SettingSource::Default {
                origins.push((bound.name(), source));
            }
            value
        };
        let mut bounds = ResourceBounds::default();
        for bound in ResourceBound::iter() {
            if let Some(value) = limit(bound) {
                bounds.set_limit(bound, value);
            }
        }
        let (log_level, log_source) = match log_level {
            Some(level) => (
                level,
                SettingSource::of_argument(matches.value_source(LOG_LEVEL_ARGUMENT))
                    .unwrap_or(SettingSource::Flag),
            ),
            None => match loaded.file.log_level() {
                Some(level) => (level, SettingSource::File),
                None => (LogLevel::default(), SettingSource::Default),
            },
        };
        if log_source != SettingSource::Default {
            origins.push((LOG_LEVEL_KEY, log_source));
        }
        Ok(Self {
            bounds,
            log_level,
            file: loaded.path,
            origins,
        })
    }

    /// Warns about each api-response-size advice of the resolved limits; no limit is refused for it.
    pub(crate) fn warn_response_size_advisories(&self) {
        for advisory in self.bounds.response_size_advisories() {
            match advisory {
                ResponseSizeAdvisory::AbovePassMemory {
                    response_size,
                    pass_memory,
                } => tracing::warn!(
                    "api-response-size {response_size} bytes is above pass-memory {pass_memory} bytes"
                ),
                ResponseSizeAdvisory::BelowRequestSize {
                    response_size,
                    request_size,
                } => tracing::warn!(
                    "api-response-size {response_size} bytes is below api-request-size {request_size} bytes"
                ),
            }
        }
    }

    /// The limits of the resource bounds.
    pub(crate) const fn bounds(&self) -> &ResourceBounds {
        &self.bounds
    }

    /// The log level.
    pub(crate) const fn log_level(&self) -> LogLevel {
        self.log_level
    }

    /// The configuration file the run read, if there was one.
    pub(crate) fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The settings that did not come from a default, each with the layer it came from.
    pub(crate) fn origins(&self) -> &[(&'static str, SettingSource)] {
        &self.origins
    }
}
