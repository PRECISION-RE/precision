pub use precision_msvc::{FuncInfoCount, MsvcMetadataError, MsvcRecoveryError};

pub(crate) use funcinfo_record_error::FuncInfoRecordError;
mod coff_walk_refusal;
mod funcinfo_error;
mod funcinfo_record_error;
mod funcinfo_walk_error;

pub(crate) use coff_walk_refusal::CoffWalkRefusal;
pub use funcinfo_error::FuncInfoError;
pub use funcinfo_walk_error::FuncInfoWalkError;
