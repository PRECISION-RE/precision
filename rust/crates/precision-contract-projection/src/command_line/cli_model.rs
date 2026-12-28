use super::argument_reader::arguments_of;
use super::cli_command::CliCommand;
use super::error::CliModelError;
use crate::descriptor::DescriptorModel;
use crate::json_schema::SchemaProjector;

/// The command line as the contract describes it: one subcommand per operation.
///
/// Each command carries the JSON Schema of its request and response, the same the MCP tools publish, so the two
/// surfaces describe an operation alike.
#[derive(Debug, Clone, PartialEq)]
pub struct CliModel {
    commands: Vec<CliCommand>,
}

impl CliModel {
    /// The model of every operation of `model`, in declaration order.
    ///
    /// # Errors
    ///
    /// [`CliModelError`] for missing registry options, invalid descriptor options or schema projection failures.
    pub fn of(model: &DescriptorModel) -> Result<Self, CliModelError> {
        let projector = SchemaProjector::new(model);
        let mut commands = Vec::new();
        for operation in model.operations()? {
            let method = operation.full_name();
            let options =
                operation
                    .options()
                    .ok_or_else(|| CliModelError::MethodWithoutOptions {
                        method: method.clone(),
                    })?;
            let request =
                model
                    .message(operation.input())
                    .ok_or_else(|| CliModelError::RequestNotFound {
                        method: method.clone(),
                        message: operation.input().to_owned(),
                    })?;
            let schemas = projector.operation_schemas(&operation)?;
            commands.push(
                CliCommand::builder()
                    .name(options.cli_name().to_owned())
                    .operation(method.clone())
                    .maybe_summary(model.documentation(&method).map(str::to_owned))
                    .effect(options.effect())
                    .long_running(options.long_running())
                    .paged(model.is_paged(&operation))
                    .maybe_response_budget(model.response_budget_field(&operation))
                    .arguments(arguments_of(model, request)?)
                    .input_schema(schemas.input().clone())
                    .output_schema(schemas.output().clone())
                    .build(),
            );
        }
        Ok(Self { commands })
    }

    /// The commands, in declaration order.
    #[must_use]
    pub fn commands(&self) -> &[CliCommand] {
        &self.commands
    }

    /// The command named `name`.
    #[must_use]
    pub fn command(&self, name: &str) -> Option<&CliCommand> {
        self.commands.iter().find(|command| command.name() == name)
    }
}
