use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, Command};
use precision_contract_projection::{ArgumentKind, Cardinality, CliCommand};

use crate::constants::{ENVIRONMENT_PREFIX, SINGLE_PAGE};
use crate::enum_names::EnumNames;
use crate::leaf_argument::LeafArgument;
use crate::selection::SelectionGroups;

/// Builds the clap command of an operation from its entry of the command model.
///
/// Every argument declares its environment variant under the prefix of the binary and the name of the command, so
/// `--path` of `load` is also `PRECISION_LOAD_PATH`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandBuilder;

impl CommandBuilder {
    /// The subcommand for `command`.
    pub(crate) fn build(command: &CliCommand) -> Command {
        let mut subcommand = Command::new(command.name().to_owned());
        if let Some(summary) = command.summary() {
            subcommand = subcommand.about(summary.lines().next().unwrap_or_default().to_owned());
        }
        let leaves = LeafArgument::of(command.arguments(), "");
        for leaf in &leaves {
            subcommand = subcommand.arg(Self::argument(command.name(), leaf));
        }
        if command.paged() {
            subcommand = subcommand.arg(
                Arg::new(SINGLE_PAGE)
                    .long(SINGLE_PAGE)
                    .env(Self::environment_variable(command.name(), SINGLE_PAGE))
                    .action(ArgAction::SetTrue)
                    .help(
                        "Return one page. Resume with --page-token when a next token is present.",
                    ),
            );
        }
        SelectionGroups::apply(subcommand, command.arguments())
    }

    /// The name of the environment variable of an argument of a command.
    pub(crate) fn environment_variable(command: &str, argument: &str) -> String {
        format!("{ENVIRONMENT_PREFIX}{command}_{argument}")
            .to_ascii_uppercase()
            .replace('-', "_")
    }

    fn argument(command: &str, leaf: &LeafArgument<'_>) -> Arg {
        let argument = leaf.argument();
        let mut arg = Arg::new(leaf.id().to_owned())
            .long(leaf.id().to_owned())
            .env(Self::environment_variable(command, leaf.id()));
        if let Some(description) = argument.description() {
            arg = arg.help(description.trim().to_owned());
        }
        match (argument.cardinality(), argument.kind()) {
            (Cardinality::Single, ArgumentKind::Boolean) => arg.action(ArgAction::SetTrue),
            (Cardinality::Repeated, kind) => Self::typed(arg.action(ArgAction::Append), kind),
            (Cardinality::Map { .. }, _) => arg.action(ArgAction::Append).value_name("KEY=VALUE"),
            (_, kind) => Self::typed(arg.action(ArgAction::Set), kind),
        }
    }

    fn typed(arg: Arg, kind: &ArgumentKind) -> Arg {
        match kind {
            ArgumentKind::Enumeration(values) => {
                let names: Vec<String> = EnumNames::of(values)
                    .into_iter()
                    .map(|(short, _)| short)
                    .collect();
                arg.value_parser(PossibleValuesParser::new(names))
            }
            ArgumentKind::Text => arg.value_name("TEXT"),
            ArgumentKind::Bytes => arg.value_name("BASE64"),
            ArgumentKind::Boolean => arg.value_name("BOOL"),
            ArgumentKind::Signed32 | ArgumentKind::Signed64 => {
                arg.allow_negative_numbers(true).value_name("INTEGER")
            }
            ArgumentKind::Unsigned32 | ArgumentKind::Unsigned64 => {
                arg.allow_negative_numbers(true).value_name("NUMBER")
            }
            ArgumentKind::Float | ArgumentKind::Double => {
                arg.allow_negative_numbers(true).value_name("DECIMAL")
            }
            ArgumentKind::Message(_) => arg.value_name("JSON"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CommandBuilder;

    #[test]
    fn the_environment_variable_names_the_binary_the_command_and_the_argument() {
        assert_eq!(
            CommandBuilder::environment_variable("rename-function", "element-input"),
            "PRECISION_RENAME_FUNCTION_ELEMENT_INPUT"
        );
    }
}
