use thiserror::Error;

/// Refusal to prepare a descriptor-owned response-byte offer.
#[derive(Debug, Error)]
pub enum ResponseBudgetError {
    /// Actual immutable request descriptor lacks its recorded offer field.
    #[error("response offer field {field} is absent from request descriptor {message}")]
    MissingField {
        /// Full input message name from the contract.
        message: String,
        /// Original offer field name from the contract.
        field: String,
    },
    /// Original checked dynamic field mutation refusal.
    #[error("response offer cannot be assigned to its request field")]
    Projection(#[source] buffa_descriptor::reflect::ReflectError),
    /// Original complete request encoding refusal.
    #[error("the response-budgeted request cannot be encoded")]
    Encoding(#[source] serde_json::Error),
}
