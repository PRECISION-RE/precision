mod admission;
mod canonical_record;
mod canonical_set;
mod canonical_write;
mod content_walk;
mod diagnostic_preparation;
mod diagnostic_reservation;
mod emission;
mod error;
mod first_members;
mod identity_content;
mod identity_record;
mod native_size;
use native_size::native_size;
mod safe_integer;
mod source;
mod stored_root;

pub(crate) use admission::admit_record_size;
pub use canonical_record::{decode_record, encode_record};
pub(crate) use canonical_set::canonical_set;
pub use diagnostic_preparation::{DiagnosticPreparationError, diagnostic_reservation};
pub use emission::{
    ByteSink, CompareSink, CountSink, EmissionMode, EmissionSink, HashSink, SliceSink,
    SliceSinkError, emit_scoped, emit_scoped_checked, emit_scoped_until, encode_scoped,
    write_canonical_json_character,
};
pub use error::{
    CheckedEmissionError, DiagnosticNumber, EmissionError, GrammarError, IdentityNumberError,
    ModelSourceError, RecordError, SourceError, SourceStructureError, StoredRootError,
};
pub use identity_record::encode_identity;
pub use scratch_reservation_error::ScratchReservationError;
pub use source::{
    CheckedSourceEvent, Expectation, SourceDocument, SourceEvent, SourceKind, SourceMode,
    SourceText, SourceTextError, visit_checked_source, visit_source,
};
pub use stored_root::read_exact_stored_claim_index_checked;
#[doc(hidden)]
pub use stored_root::read_exact_stored_claim_index_checked_in_backend_reply;
#[doc(hidden)]
pub use stored_root::{
    CanonicalStoredMember, CanonicalStoredTail, CanonicalStoredTerminal, CompactStoredObject,
    StoredTerminalLocations,
};
pub use stored_root::{
    CanonicalStoredMembers, CanonicalStoredRoot, CanonicalStoredRootMembers, CanonicalStoredValue,
    CanonicalStoredValues, CheckedStoredObjectModel, CompactStoredSpan, STORED_ROOT_STACK_BYTES,
    StoredFirstText, StoredMemberLiteral, StoredObjectModel, StoredScalar, StoredValueSpan,
    WideStoredSpan, is_canonical_stored_element, is_canonical_stored_virtual_address,
    open_stored_claim_checked, open_stored_claim_with_keys_checked, open_stored_object,
    open_stored_object_checked, open_stored_root, open_stored_root_checked,
    read_stored_claim_element_span_checked, read_stored_claim_id_checked,
    read_stored_claim_index_checked, validate_stored_root, validate_stored_root_checked,
};
pub use stored_root::{
    CanonicalStoredObject, ObservedRecordField, ObservedRecordLayout, StoredInspectionFields,
    StoredInspectionReply, StoredLastMemberValidation, StoredMemberLocations, StoredMemberReplay,
    StoredMemberValidation, StoredMemberVisitor, StoredObjectObservation,
    StoredObjectObservationLoan, StoredTerminalMemberValidation, inspect_stored_object_in,
    inspect_stored_object_observing_in, inspect_stored_object_with_admitted_observation_in,
    open_stored_object_with_members, open_stored_object_with_members_in,
};
#[doc(hidden)]
pub use stored_root::{RootStoredMemberContext, StoredFieldsContext, StoredMemberContext};
pub use stored_root::{StoredResourceMap, StoredResourceMembership, open_stored_resource_map};

mod canonical_lines;
mod record_file_writer;
pub(crate) use canonical_lines::{CanonicalLines, encode_records};
pub use error::RecordFileError;
pub(crate) use record_file_writer::RecordFileWriter;
mod refusal_transfer;
mod scratch_reservation;
mod scratch_reservation_backing;
mod scratch_reservation_error;
#[cfg(test)]
mod scratch_reservation_test_support;
