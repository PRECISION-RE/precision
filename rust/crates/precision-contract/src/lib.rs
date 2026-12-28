//! The Connect API contract of Precision.
//!
//! The `.proto` files under `proto/` are the only hand-edited contract. The build script compiles them in pure Rust,
//! refuses a contract that breaks a guardrail, and generates the wire types, the service traits and the validators
//! this crate exposes, with the descriptor set it embeds. The core crates never see these types: the adapters map
//! them to the domain.

#![forbid(unsafe_code)]

mod constants;
mod validators;
mod wire;

pub use constants::DESCRIPTOR_SET;
pub use wire::precision;
