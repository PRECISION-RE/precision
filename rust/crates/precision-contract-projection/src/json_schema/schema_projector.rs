use serde_json::Value;

use super::error::SchemaError;
use super::schema_builder::SchemaBuilder;
use crate::descriptor::{DescriptorModel, Operation};

/// The JSON Schema 2020-12 of the messages of a contract, in the form `ProtoJSON` writes them.
///
/// The same schema serves the MCP tool list and the command line model, so every surface describes an operation
/// with the same input and output schema.
#[derive(Debug, Clone, Copy)]
pub struct SchemaProjector<'a> {
    model: &'a DescriptorModel,
}

/// The input and output schemas of one operation.
#[derive(Debug, Clone, PartialEq)]
pub struct OperationSchemas {
    input: Value,
    output: Value,
}

impl OperationSchemas {
    /// The schema of the request message.
    #[must_use]
    pub const fn input(&self) -> &Value {
        &self.input
    }

    /// The schema of the response message.
    #[must_use]
    pub const fn output(&self) -> &Value {
        &self.output
    }
}

impl<'a> SchemaProjector<'a> {
    /// The projector of `model`.
    #[must_use]
    pub const fn new(model: &'a DescriptorModel) -> Self {
        Self { model }
    }

    /// The schema of the message `full_name`, with the definitions of every message it reaches under `$defs`.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownMessage`] for a name the set does not hold, [`SchemaError::UnsupportedWellKnownType`]
    /// for a well-known type the projection does not publish, [`SchemaError::Descriptor`] when the options of a
    /// field cannot be read.
    pub fn message_schema(&self, full_name: &str) -> Result<Value, SchemaError> {
        SchemaBuilder::build(self.model, full_name)
    }

    /// The input and output schemas of `operation`.
    ///
    /// # Errors
    ///
    /// The errors of [`message_schema`](Self::message_schema).
    pub fn operation_schemas(
        &self,
        operation: &Operation,
    ) -> Result<OperationSchemas, SchemaError> {
        Ok(OperationSchemas {
            input: self.message_schema(operation.input())?,
            output: self.message_schema(operation.output())?,
        })
    }
}
