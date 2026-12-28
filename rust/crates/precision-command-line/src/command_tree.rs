use clap::{ArgMatches, Command};
use precision_contract_projection::{CliCommand, CliModel};

use crate::command_builder::CommandBuilder;
use crate::constants::SINGLE_PAGE;
use crate::error::CommandLineError;
use crate::invocation::Invocation;
use crate::request_builder::RequestBuilder;

/// The commands of the registry operations, built from the command model.
///
/// The tree has one subcommand per operation, named by the registry; the binary adds its own commands beside
/// them. An invocation parsed from the matches of a subcommand becomes the request that operation takes.
#[derive(Debug, Clone)]
pub struct CommandTree {
    model: CliModel,
}

impl CommandTree {
    /// The tree of the operations of `model`.
    #[must_use]
    pub const fn new(model: CliModel) -> Self {
        Self { model }
    }

    /// The model the tree is built from.
    #[must_use]
    pub const fn model(&self) -> &CliModel {
        &self.model
    }

    /// One clap subcommand per operation, in the order of the contract.
    #[must_use]
    pub fn subcommands(&self) -> Vec<Command> {
        self.model
            .commands()
            .iter()
            .map(CommandBuilder::build)
            .collect()
    }

    /// The command named `name`.
    #[must_use]
    pub fn command(&self, name: &str) -> Option<&CliCommand> {
        self.model.command(name)
    }

    /// The invocation of the command `name` for the matches of its arguments.
    ///
    /// # Errors
    ///
    /// [`CommandLineError::UnknownCommand`] for a name the registry does not know,
    /// [`CommandLineError::InvalidValue`] for a value its argument cannot take, and
    /// [`CommandLineError::MalformedOperation`] for an operation whose name is not that of a method.
    pub fn invocation(
        &self,
        name: &str,
        matches: &ArgMatches,
    ) -> Result<Invocation, CommandLineError> {
        let command = self
            .model
            .command(name)
            .ok_or_else(|| CommandLineError::UnknownCommand {
                name: name.to_owned(),
            })?;
        let (service, method) = command.operation().rsplit_once('.').ok_or_else(|| {
            CommandLineError::MalformedOperation {
                operation: command.operation().to_owned(),
            }
        })?;
        let request = RequestBuilder::build(command, matches)?;
        Ok(Invocation::builder()
            .command(name.to_owned())
            .path(format!("/{service}/{method}"))
            .body(request.to_string())
            .paged(command.paged())
            .single_page(command.paged() && matches.get_flag(SINGLE_PAGE))
            .maybe_response_budget(command.response_budget().cloned())
            .build())
    }
}
