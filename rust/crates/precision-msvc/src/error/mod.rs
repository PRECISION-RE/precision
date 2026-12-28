mod msvc_metadata_error;
mod msvc_recovery_error;
mod utf8_encoding;

pub use msvc_metadata_error::MsvcMetadataError;
pub use msvc_recovery_error::MsvcRecoveryError;

mod funcinfo_count;
mod msvc_exception_error;
pub use funcinfo_count::FuncInfoCount;
pub use msvc_exception_error::MsvcExceptionError;
