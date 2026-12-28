use clap::parser::ValueSource;

/// Configuration layer in precedence order: command line, environment, user file, built-in default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingSource {
    /// An option on the command line.
    Flag,
    /// A variable of the environment.
    Environment,
    /// The configuration file of the user.
    File,
    /// The built-in default.
    Default,
}

impl SettingSource {
    /// The layer clap recorded for an option, `None` when the option was not given and has no default.
    pub(crate) const fn of_argument(source: Option<ValueSource>) -> Option<Self> {
        match source {
            Some(ValueSource::CommandLine) => Some(Self::Flag),
            Some(ValueSource::EnvVariable) => Some(Self::Environment),
            Some(ValueSource::DefaultValue) => Some(Self::Default),
            Some(_) | None => None,
        }
    }

    /// How the startup line calls the layer.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Flag => "command line",
            Self::Environment => "environment",
            Self::File => "file",
            Self::Default => "default",
        }
    }
}
