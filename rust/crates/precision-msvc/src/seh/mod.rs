mod constants;
mod enclosing_parent;
mod encoded_scope_record;
mod error;
mod probe;
mod scope_layout;
mod seh3_scope_records;
mod seh4_cookie_offsets;
mod seh4_function;
mod seh4_registration;
mod seh4_registration_helper;
mod seh4_scope_records;
mod seh4_scope_request;
mod seh4_scope_table;
mod seh_handler_call;
mod seh_metadata_diagnostic;
mod seh_scope_record;
mod seh_state_write;

pub use constants::{
    SEH_FILTER_WORD, SEH_HANDLER_WORD, SEH_SCOPE_RECORD_BYTES, SEH_SCOPE_RECORD_WORDS,
    SEH_X86_TRY_LEVEL_OFFSET, SEH3_TOPMOST_TRY_LEVEL, SEH4_COOKIE_WORDS, SEH4_HEADER_BYTES,
    SEH4_TOPMOST_TRY_LEVEL,
};
pub use enclosing_parent::enclosing_parent;
pub use encoded_scope_record::EncodedScopeRecord;
pub use error::EnclosingFault;
pub use error::{
    Seh3ScopeError, Seh4RecordError, Seh4ScopeError, SehRecoveryError, SehScopeError,
    UnsupportedSehRuntime,
};
pub use probe::{probe_seh4_helper_registration, probe_seh4_registration};
pub use scope_layout::ScopeLayout;
pub use seh_handler_call::SehHandlerCall;
pub use seh_metadata_diagnostic::SehMetadataDiagnostic;
pub use seh_scope_record::SehScopeRecord;
pub use seh_state_write::SehStateWrite;
pub use seh3_scope_records::decode_seh3_scope_records;
pub use seh4_cookie_offsets::Seh4CookieOffsets;
pub use seh4_function::Seh4Function;
pub use seh4_registration::Seh4Registration;
pub use seh4_registration_helper::Seh4RegistrationHelper;
pub use seh4_scope_records::{decode_seh4_scope_record, seh4_scope_record_count};
pub use seh4_scope_request::Seh4ScopeRequest;
pub use seh4_scope_table::Seh4ScopeTable;
