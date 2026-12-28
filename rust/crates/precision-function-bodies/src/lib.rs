//! Complete borrowed function-body backing and format-neutral exact content identity.

#![forbid(unsafe_code)]

mod backing;
mod content;
mod error;
mod traversal;

pub use backing::FunctionBodyBacking;
pub use content::{FunctionBodyContent, FunctionBodyContentIdentity, FunctionBodyContentInput};
pub use error::FunctionBodyContentError;
