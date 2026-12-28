//! The build of the contract: compile the proto files, check the guardrails, generate the wire types, the service
//! traits and the validators.
//!
//! The build script runs it, and the tests of the crate run it over fixtures to prove that a contract breaking a
//! guardrail fails the build.

mod constants;
mod contract_pipeline;
mod error;
pub(crate) mod output_names;
mod validator_modules;

pub(crate) use contract_pipeline::ContractPipeline;
pub(crate) use error::PipelineError;
