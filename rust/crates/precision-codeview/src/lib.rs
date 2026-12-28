//! Original `CodeView` framing and borrowed procedure evidence.

#![forbid(unsafe_code)]

mod error;
mod scope;
mod section;
mod symbols;

pub use error::{CodeViewReadError, CodeViewScopeReadError};
pub use scope::{CodeViewScopeIndex, CodeViewScopeOutcome, CodeViewSequentialScope};
pub use section::{
    CodeViewDebugSection, CodeViewFormat, CodeViewSubsection, CodeViewSubsectionKind,
    CodeViewSubsections,
};
pub use symbols::{
    CodeViewItemId, CodeViewProcedure, CodeViewProcedureLocationFields, CodeViewProcedureReference,
    CodeViewSymbol, CodeViewSymbols,
};
