//! Authoritative operation table built from a validated contract descriptor set.
//!
//! CLI, MCP and API share effect classes, command names, MCP exposure and idempotency.
//! Surfaces define no independent operation lists.

#![forbid(unsafe_code)]

mod error;
mod operation_registry;
mod registered_operation;

pub use error::RegistryError;
pub use operation_registry::OperationRegistry;
pub use precision_contract_projection::ResponseBudgetField;
pub use registered_operation::RegisteredOperation;
