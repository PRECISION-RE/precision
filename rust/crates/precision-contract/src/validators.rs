//! The validators generated from the `buf.validate` rules of the proto files.
#![allow(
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

include!(concat!(env!("OUT_DIR"), "/validators.rs"));
