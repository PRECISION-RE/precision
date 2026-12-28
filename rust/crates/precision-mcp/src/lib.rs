//! The MCP server of the daemon.
//!
//! The tools are generated from the operation registry: one tool per operation exposed as a tool, named as the
//! command line names it, with the input and output schema of the contract and hints derived from the effect class
//! of the operation. A call goes through the handlers of the API as `ProtoJSON`, with the attribution in the
//! headers, so the answer is the one every other surface gets, but for the texts the product did not write: the
//! contract declares which they are, and each reaches the client inside a mark its text cannot forge.
//! A long operation runs as a task of the MCP tasks extension when the client declares it.

#![forbid(unsafe_code)]

mod attribution;
mod catalog;
pub mod constants;
mod error;
mod marking;
mod server;
mod transport;

pub use transport::{McpTransport, McpTransportError};

pub use attribution::{AttributionMeta, AttributionMetaError};
pub use catalog::{CatalogTool, EffectAnnotations, ToolCatalog};
pub use error::McpSetupError;
pub use marking::{MarkedAnswer, TextMarks};
pub use server::{CallOutcome, McpServer, TaskView};
