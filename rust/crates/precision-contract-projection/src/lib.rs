//! The descriptor model of the API contract and its projections.
//!
//! The `.proto` files are the only hand-edited contract. This crate compiles them in pure Rust, reads the compiled
//! descriptor set through one model, checks the guardrails the contract must satisfy, and projects the contract to
//! the JSON Schema of the MCP tools, to the command line model and to the compatibility diff against the last
//! released contract. It reads descriptor bytes and never the generated types, so the contract build script can
//! use it.

#![forbid(unsafe_code)]

mod command_line;
mod compatibility;
mod compile;
mod descriptor;
mod guardrails;
mod json_schema;
mod rules;

pub use command_line::{
    ArgumentKind, Cardinality, CliArgument, CliCommand, CliModel, CliModelError,
};
pub use compatibility::{CompatibilityDiff, CompatibilityReport, Incompatibility};
pub use compile::{CompileError, CompiledContract, SourceInfo, SourceSet, proto_files};
pub use descriptor::{
    DescriptorError, DescriptorModel, EffectClass, Idempotency, McpExposure, Operation,
    OperationOptions, OptionValueKind, ResponseBudgetError, ResponseBudgetField,
    ResponseBudgetRequest, TextOrigin,
};
pub use guardrails::{BoundedKind, GuardrailChecker, GuardrailReport, GuardrailViolation};
pub use json_schema::{
    OperationSchemas, RuleProjection, SchemaError, SchemaProjector, TEXT_ORIGIN_KEYWORD,
};
pub use rules::{RuleCatalog, RuleEntry, RuleScope, RuleStatus, RuleValue};
