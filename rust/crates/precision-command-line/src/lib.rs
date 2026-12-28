//! The command line of the registry operations.
//!
//! The command model of the contract gives one subcommand per operation and one argument per field of its request.
//! This crate builds the clap commands from it, declares an environment variant under the prefix of the binary on
//! every argument, turns the matches of an invocation into the `ProtoJSON` request of the operation, sends it over
//! a transport, and shows the answer, with the addresses in hexadecimal. The wire never carries a hexadecimal
//! address: the presentation is the command line's own.
//! The answers that show code have a listing a person reads beside the JSON.

#![forbid(unsafe_code)]

mod command_builder;
mod command_tree;
pub mod constants;
mod enum_names;
mod error;
mod invocation;
mod leaf_argument;
mod listing;
mod presentation;
mod request_builder;
mod selection;

pub use command_tree::CommandTree;
pub use error::CommandLineError;
pub use invocation::Invocation;
pub use listing::{ListedPage, Listing};
pub use presentation::Presentation;
