use clap::ArgMatches;
use clap::parser::ValueSource;
use precision_resource_bounds::{IntoEnumIterator as _, ResourceBound};

use crate::configuration::{SettingSource, Settings};
use crate::constants::{BINARY_NAME, REPORTED_OPTIONS, VERSION};

/// The line a long-running command writes first: the version and where its configuration comes from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StartupLine;

impl StartupLine {
    /// Startup line with the command, configuration file and option sources.
    /// Includes each setting selected outside the built-in defaults.
    pub(crate) fn of(
        command: &str,
        detail: &str,
        matches: &ArgMatches,
        settings: &Settings,
    ) -> String {
        let mut sources: Vec<String> = REPORTED_OPTIONS
            .iter()
            .map(|option| {
                format!(
                    "{}: {}",
                    option.replace('_', "-"),
                    Self::source(matches, option)
                )
            })
            .collect();
        sources.push(format!(
            "configuration file: {}",
            settings
                .file()
                .map_or_else(|| "none".to_owned(), |path| path.display().to_string())
        ));
        sources.extend(
            settings
                .origins()
                .iter()
                .map(|(name, source): &(&str, SettingSource)| {
                    let origin = format!("{name}: {}", source.name());
                    match ResourceBound::iter().find(|bound| bound.name() == *name) {
                        Some(bound) => format!(
                            "{origin} [limit={} {}]",
                            settings.bounds().limit(bound),
                            bound.unit()
                        ),
                        None => origin,
                    }
                }),
        );
        format!(
            "{BINARY_NAME} {VERSION} {command}: {detail} (configuration: {})",
            sources.join(", ")
        )
    }

    fn source(matches: &ArgMatches, option: &str) -> &'static str {
        match matches.value_source(option) {
            Some(ValueSource::CommandLine) => SettingSource::Flag.name(),
            Some(ValueSource::EnvVariable) => SettingSource::Environment.name(),
            Some(ValueSource::DefaultValue) => SettingSource::Default.name(),
            Some(_) | None => "unknown",
        }
    }
}
