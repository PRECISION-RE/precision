//! Qualified original COFF function extents, each carrying the identity of the object it was derived from.

#![forbid(unsafe_code)]

mod attribution;
mod classification;
mod constants;
mod declaration;
mod error;
mod exception_entries;
mod verdict;
mod witness;

pub use attribution::{CoffFunctionExtents, qualify_function_extents};
pub use classification::{CoffByteClass, CoffByteClassRange};
pub use declaration::{CoffDeclarationSource, CoffFunctionDeclaration};
pub use error::{CoffCodeViewRefusal, CoffExtentError, UndecodedTable};
pub use verdict::{
    CoffExitEvidence, CoffExtentCause, CoffExtentVerdict, CoffFunctionExtent,
    CoffReferenceEvidence, CoffSectionClasses, CoffTableEvidence,
};
pub use witness::{
    CoffExtentWitness, CoffObjectOrigin, CoffWitnessDestination, CoffWitnessField,
    CoffWitnessRelation, CoffWitnessSpot,
};
