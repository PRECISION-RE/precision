use clap::Arg;
use clap::value_parser;
use precision_command_line::constants::ENVIRONMENT_PREFIX;
use precision_resource_bounds::{IntoEnumIterator as _, ResourceBound};

/// Resource-bound options generated from the registered bounds.
///
/// Each option uses its bound name, such as `--input-size`.
/// Environment names use capitals and the binary prefix, such as `PRECISION_INPUT_SIZE`.
/// Defaults remain unset so the configuration file can supply values.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BoundArguments;

impl BoundArguments {
    /// The options, ready to join the global options of the command line.
    pub(crate) fn definitions() -> Vec<Arg> {
        ResourceBound::iter()
            .map(|bound| {
                Arg::new(bound.name())
                    .long(bound.name())
                    .global(true)
                    .help_heading("Resource limits")
                    .hide_short_help(true)
                    .env(Self::environment_variable(bound))
                    .value_name(bound.unit().name().to_uppercase())
                    .allow_negative_numbers(true)
                    .value_parser(value_parser!(u64))
                    .help(format!(
                        "Limit on {}, in {}; the default is {}.",
                        bound.metadata().description(),
                        bound.unit(),
                        bound.metadata().default_limit()
                    ))
            })
            .collect()
    }

    /// The environment variable of the option of `bound`.
    pub(crate) fn environment_variable(bound: ResourceBound) -> String {
        format!(
            "{ENVIRONMENT_PREFIX}{}",
            bound.name().replace('-', "_").to_uppercase()
        )
    }
}
