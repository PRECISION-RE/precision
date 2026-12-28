//! The contract as built: its descriptor set, its operations, its validators, and the projections that derive from it.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod arbitrary_message;
#[cfg(test)]
mod conformance;
#[cfg(test)]
mod guardrails;
#[cfg(test)]
mod native_resources;
#[cfg(test)]
mod operations;
#[cfg(test)]
mod parity;
#[cfg(test)]
mod provenance;
#[cfg(test)]
mod rules;
#[cfg(test)]
mod support;

/// The wire types of the fixtures of the tests, generated beside the contract by the build script.
#[cfg(test)]
#[allow(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    missing_docs,
    missing_debug_implementations,
    unreachable_pub,
    rust_2018_idioms,
    reason = "generated code follows the conventions of its generator, not those of the workspace"
)]
mod generated {
    connectrpc::include_generated!("fixtures/wire/_connectrpc.rs");
}

/// The validators of the fixtures, generated from their `buf.validate` rules.
#[cfg(test)]
#[allow(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    missing_docs,
    missing_debug_implementations,
    unreachable_pub,
    rust_2018_idioms,
    unused_imports,
    reason = "generated code follows the conventions of its generator, not those of the workspace"
)]
mod fixture_validators {
    include!(concat!(env!("OUT_DIR"), "/fixtures/validators.rs"));
}

/// The generated validators name the wire types of their package from the root of the crate.
#[cfg(test)]
use generated::precision;

/// The build pipeline of the crate, run here over contracts that break its guardrails.
#[cfg(test)]
#[path = "../../build/pipeline/mod.rs"]
mod pipeline;
