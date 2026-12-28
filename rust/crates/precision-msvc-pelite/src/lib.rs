//! Bounded PE32 MSVC metadata recovery over safe format readers.
#![forbid(unsafe_code)]

mod reproducibility;
pub use reproducibility::AttestedPeliteMsvcMetadata;

mod error;
mod exceptions;
mod metadata;
mod reader;
mod rtti;
mod seh;

pub use error::{MsvcMetadataError, MsvcRecoveryError};
pub use metadata::PeliteMsvcMetadata;
pub use rtti::{MsvcMetadataDiagnostic, MsvcMetadataRecovery, recover_rtti};

pub use exceptions::{
    FuncInfoCount, FuncInfoError, FuncInfoTarget, FuncInfoWalkError, funcinfo_code_targets,
    recover_exception_function, recover_throw_information,
};
pub use seh::recover_seh4_scope_table;
