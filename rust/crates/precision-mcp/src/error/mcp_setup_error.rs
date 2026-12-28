use precision_contract_projection::SchemaError;
use thiserror::Error;

/// Why the tools of the server cannot be built from the registry.
#[derive(Debug, Error)]
pub enum McpSetupError {
    /// The schema of a message cannot be built.
    #[error("the schema of the operation {operation} cannot be built")]
    Schema {
        /// The operation.
        operation: String,
        /// Why.
        #[source]
        source: SchemaError,
    },
    /// The schema of a message is not an object, which MCP requires of the schema of a tool.
    #[error("the {which} schema of the operation {operation} is not an object")]
    SchemaNotAnObject {
        /// The operation.
        operation: String,
        /// `input` or `output`.
        which: &'static str,
    },
}
