//! Shared MSVC metadata contracts and candidate evidence.
#![forbid(unsafe_code)]

mod constants;
mod error;
mod metadata;
mod seh;
mod virtual_tables;

pub use error::{FuncInfoCount, MsvcExceptionError, MsvcMetadataError, MsvcRecoveryError};
pub use metadata::{MsvcMetadata, MsvcMetadataDiagnostic, MsvcMetadataRecovery};

pub use constants::MSVC_X86_POINTER_BYTES;
pub use seh::{
    EnclosingFault, EncodedScopeRecord, SEH_FILTER_WORD, SEH_HANDLER_WORD, SEH_SCOPE_RECORD_BYTES,
    SEH_SCOPE_RECORD_WORDS, SEH3_TOPMOST_TRY_LEVEL, SEH4_COOKIE_WORDS, SEH4_HEADER_BYTES,
    SEH4_TOPMOST_TRY_LEVEL, ScopeLayout, Seh3ScopeError, Seh4RecordError, Seh4ScopeError,
    UnsupportedSehRuntime, decode_seh3_scope_records, decode_seh4_scope_record, enclosing_parent,
    seh4_scope_record_count,
};
pub use seh::{SEH_X86_TRY_LEVEL_OFFSET, Seh4Registration, probe_seh4_registration};
pub use seh::{Seh4CookieOffsets, Seh4ScopeRequest, Seh4ScopeTable, SehScopeRecord};
pub use seh::{Seh4Function, SehHandlerCall, SehMetadataDiagnostic, SehStateWrite};
pub use seh::{Seh4RegistrationHelper, probe_seh4_helper_registration};
pub use seh::{SehRecoveryError, SehScopeError};
pub use virtual_tables::recover_virtual_table;
