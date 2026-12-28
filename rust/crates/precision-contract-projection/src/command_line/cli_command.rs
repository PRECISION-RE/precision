use bon::Builder;
use serde_json::Value;

use super::cli_argument::CliArgument;
use crate::descriptor::{EffectClass, ResponseBudgetField};

/// One subcommand: an operation of the contract as the command line presents it.
///
/// Built with [`CliCommand::builder`].
#[derive(Debug, Clone, PartialEq, Builder)]
pub struct CliCommand {
    name: String,
    operation: String,
    summary: Option<String>,
    effect: EffectClass,
    long_running: bool,
    paged: bool,
    response_budget: Option<ResponseBudgetField>,
    arguments: Vec<CliArgument>,
    input_schema: Value,
    output_schema: Value,
}

impl CliCommand {
    /// Name of the subcommand, in kebab case.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Full name of the method of the operation.
    #[must_use]
    pub fn operation(&self) -> &str {
        &self.operation
    }

    /// The comment written before the method, when it has one.
    #[must_use]
    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    /// What the operation does to the project.
    #[must_use]
    pub const fn effect(&self) -> EffectClass {
        self.effect
    }

    /// Whether the operation pages its response: its request has `page_size` and `page_token` and its response has
    /// `next_page_token`, the AIP-158 fields.
    #[must_use]
    pub const fn paged(&self) -> bool {
        self.paged
    }

    /// Independent response-byte offer and its descriptor-owned `ProtoJSON` spellings.
    #[must_use]
    pub fn response_budget(&self) -> Option<&ResponseBudgetField> {
        self.response_budget.as_ref()
    }

    /// Whether the operation may run long enough to be offered as a task.
    #[must_use]
    pub const fn long_running(&self) -> bool {
        self.long_running
    }

    /// The arguments, one per field of the request message, in declaration order.
    #[must_use]
    pub fn arguments(&self) -> &[CliArgument] {
        &self.arguments
    }

    /// The JSON Schema of the request.
    #[must_use]
    pub const fn input_schema(&self) -> &Value {
        &self.input_schema
    }

    /// The JSON Schema of the response.
    #[must_use]
    pub const fn output_schema(&self) -> &Value {
        &self.output_schema
    }
}
