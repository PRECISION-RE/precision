//! Original embedded `CodeView` records, sequential scopes and COFF source relations.

#![forbid(unsafe_code)]

mod constants;
mod error;
mod location;
mod section;

pub use constants::DEBUG_S_SECTION_NAME;
pub use error::CodeViewCoffReadError;
pub use location::{CodeViewCoffCodeSpan, CodeViewCoffLocation};
pub use section::{
    CodeViewCoffProcedure, CodeViewCoffProcedureOutcome, CodeViewCoffSection, CodeViewCoffStream,
};
