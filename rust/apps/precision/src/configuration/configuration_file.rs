use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use precision_resource_bounds::{IntoEnumIterator as _, ResourceBound};
use serde::Deserialize;

use super::log_level::LogLevel;
use crate::constants::{CONFIGURATION_DIRECTORY, CONFIGURATION_FILE_NAME, LOG_LEVEL_KEY};
use crate::error::ApplicationError;

/// Persisted resource limits and log level from the user's TOML configuration.
///
/// Bound keys use their registered names and units, such as `input-size` in bytes.
/// `log-level` accepts a named level.
/// Unknown keys are refused.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ConfigurationFile {
    #[serde(rename = "log-level")]
    log_level: Option<LogLevel>,
    #[serde(flatten)]
    bounds: BTreeMap<String, u64>,
}

/// A configuration file and the place it was read from.
#[derive(Debug, Default)]
pub(crate) struct LoadedConfiguration {
    pub(crate) file: ConfigurationFile,
    pub(crate) path: Option<PathBuf>,
}

impl ConfigurationFile {
    /// Loads the explicit file or the user's default configuration file.
    ///
    /// An absent default file or configuration directory selects built-in defaults.
    /// An absent explicitly named file is an error.
    ///
    /// # Errors
    ///
    /// Unreadable or malformed files and unknown keys return typed configuration errors.
    pub(crate) fn load(explicit: Option<&Path>) -> Result<LoadedConfiguration, ApplicationError> {
        let (path, required) = match explicit {
            Some(path) => (path.to_path_buf(), true),
            None => match dirs::config_dir() {
                Some(directory) => (
                    directory
                        .join(CONFIGURATION_DIRECTORY)
                        .join(CONFIGURATION_FILE_NAME),
                    false,
                ),
                None => return Ok(LoadedConfiguration::default()),
            },
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !required => {
                return Ok(LoadedConfiguration::default());
            }
            Err(source) => {
                return Err(ApplicationError::ConfigurationFileUnreadable { path, source });
            }
        };
        let file: Self = toml::from_str(&text).map_err(|source| {
            ApplicationError::ConfigurationFileMalformed {
                path: path.clone(),
                source,
            }
        })?;
        file.check_keys(&path)?;
        Ok(LoadedConfiguration {
            file,
            path: Some(path),
        })
    }

    fn check_keys(&self, path: &Path) -> Result<(), ApplicationError> {
        for key in self.bounds.keys() {
            if !ResourceBound::iter().any(|bound| bound.name() == key) {
                return Err(ApplicationError::ConfigurationKeyUnknown {
                    path: path.to_path_buf(),
                    key: key.clone(),
                    known: ResourceBound::iter()
                        .map(ResourceBound::name)
                        .chain([LOG_LEVEL_KEY])
                        .collect::<Vec<_>>()
                        .join(", "),
                });
            }
        }
        Ok(())
    }

    /// The limit the file gives `bound`.
    pub(crate) fn bound(&self, bound: ResourceBound) -> Option<u64> {
        self.bounds.get(bound.name()).copied()
    }

    /// The log level the file gives.
    pub(crate) const fn log_level(&self) -> Option<LogLevel> {
        self.log_level
    }
}
