//! Bounded raw COFF material and positional symbol evidence.

#![forbid(unsafe_code)]

mod admission;
mod archive;
mod comdat;
mod coordinates;
mod error;
mod functions;
mod material;
mod relocations;
mod sections;
mod symbols;

pub use archive::{
    CoffArchive, CoffArchiveBacking, CoffArchiveMember, CoffArchiveMemberKind, CoffArchiveMembers,
};
pub use comdat::{
    CoffComdatError, CoffComdatGraph, CoffComdatIssue, CoffComdatSection, qualify_comdat,
};
pub use coordinates::{CoffSectionIndex, CoffSectionOffset};
pub use error::CoffArchiveReadError;
pub use error::CoffReadError;
pub use functions::CoffFunctionDefinition;
pub use material::CoffMaterial;
pub use relocations::{
    CoffRelocationField, CoffRelocationIndex, CoffRelocationRecord, CoffRelocationRecords,
    CoffRelocationTarget, CoffRelocationTargetError,
};
pub use sections::{
    CoffSection, CoffSectionBacking, CoffSectionDefinition, CoffSectionRangeError, CoffSectionSpan,
};
pub use symbols::{CoffNameOrigin, CoffSymbolDomain, CoffSymbolRecord, CoffSymbolRecords};
