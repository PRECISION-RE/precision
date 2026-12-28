use thiserror::Error;

use crate::descriptor::DescriptorError;

/// Why a message of the contract has no JSON Schema.
#[derive(Debug, Error)]
pub enum SchemaError {
    /// The set holds no message of that name.
    #[error("the descriptor set holds no message named {name}")]
    UnknownMessage {
        /// The name asked for.
        name: String,
    },
    /// The message is a well-known protobuf type whose `ProtoJSON` form the projection does not publish.
    #[error("the well-known type {name} has no JSON Schema in this projection")]
    UnsupportedWellKnownType {
        /// Full name of the type.
        name: String,
    },
    /// A rule the catalog calls exact has no keyword in the projection.
    #[error("the exact rule {rule} has no JSON Schema keyword")]
    ExactRuleWithoutKeyword {
        /// The rule, as `group.rule`.
        rule: String,
    },
    /// A validation rule has no projection status in the catalog.
    #[error("the rule {rule} has no projection status")]
    RuleWithoutStatus {
        /// The rule, as `group.rule`.
        rule: String,
    },
    /// The options of an element could not be read.
    #[error("{0}")]
    Descriptor(#[from] DescriptorError),
}
