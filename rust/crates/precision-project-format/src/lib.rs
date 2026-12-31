//! Canonical project tree: RFC 8785 claim lines, manifest, bounded parsing and claim-level three-way merge.

#![forbid(unsafe_code)]

mod codec;
mod conflict;
pub mod constants;
mod entity;
mod evidence;
mod layout;
mod manifest;
mod merge;
mod tree;
mod version;

pub use codec::STORED_ROOT_STACK_BYTES;
pub use codec::read_exact_stored_claim_index_checked;
#[doc(hidden)]
pub use codec::read_exact_stored_claim_index_checked_in_backend_reply;
pub use codec::{
    ByteSink, CanonicalStoredMembers, CanonicalStoredRoot, CanonicalStoredRootMembers,
    CanonicalStoredValue, CanonicalStoredValues, CheckedEmissionError, CheckedSourceEvent,
    CheckedStoredObjectModel, CompareSink, CountSink, DiagnosticNumber, DiagnosticPreparationError,
    EmissionError, EmissionMode, EmissionSink, Expectation, GrammarError, HashSink,
    IdentityNumberError, ModelSourceError, RecordError, ScratchReservationError, SliceSink,
    SliceSinkError, SourceDocument, SourceError, SourceEvent, SourceKind, SourceMode,
    SourceStructureError, SourceText, SourceTextError, StoredFirstText, StoredMemberLiteral,
    StoredObjectModel, StoredRootError, StoredScalar, decode_record, diagnostic_reservation,
    emit_scoped, emit_scoped_checked, emit_scoped_until, encode_identity, encode_record,
    encode_scoped, is_canonical_stored_element, is_canonical_stored_virtual_address,
    open_stored_claim_checked, open_stored_claim_with_keys_checked, open_stored_object,
    open_stored_object_checked, open_stored_root, open_stored_root_checked,
    read_stored_claim_element_span_checked, read_stored_claim_id_checked,
    read_stored_claim_index_checked, validate_stored_root, validate_stored_root_checked,
    visit_checked_source, visit_source, write_canonical_json_character,
};
#[doc(hidden)]
pub use codec::{
    CanonicalStoredMember, CanonicalStoredTail, CanonicalStoredTerminal, CompactStoredObject,
    StoredTerminalLocations,
};
pub use codec::{
    CanonicalStoredObject, ObservedRecordField, ObservedRecordLayout, StoredInspectionFields,
    StoredInspectionReply, StoredLastMemberValidation, StoredMemberLocations, StoredMemberReplay,
    StoredMemberValidation, StoredMemberVisitor, StoredObjectObservation,
    StoredObjectObservationLoan, StoredTerminalMemberValidation, inspect_stored_object_in,
    inspect_stored_object_observing_in, inspect_stored_object_with_admitted_observation_in,
    open_stored_object_with_members, open_stored_object_with_members_in,
};
#[doc(hidden)]
pub use codec::{CompactStoredSpan, StoredValueSpan, WideStoredSpan};
#[doc(hidden)]
pub use codec::{RootStoredMemberContext, StoredFieldsContext, StoredMemberContext};
pub use codec::{StoredResourceMap, StoredResourceMembership, open_stored_resource_map};
pub use entity::{EntityFile, EntityFileError};
pub use evidence::{
    EncodedEvidence, EvidenceChunkWindow, EvidenceFileError, EvidenceRoot, StoredEvidence,
    decode_evidence, decode_evidence_chunk, decode_evidence_chunk_window, decode_evidence_root,
    encode_evidence, encode_evidence_unbounded, encode_verified_evidence,
    namespace_evidence_digest,
};
pub use layout::{
    EntityPath, EntityPathError, EvidencePath, EvidencePathError, ProjectFile, ProjectFileError,
};
pub use manifest::{
    ManifestError, ManifestMergeRecords, ManifestMergeRecordsError, ProjectManifest,
};
pub use merge::{
    ClaimMergeEvaluation, ClaimState, ConflictMerge, EntityMerge, EntityMergeEvaluation, FileMerge,
    HistoricalFileVersions, HistoricalMergeAttempt, HistoricalMergeAttemptError,
    HistoricalMergeBase, HistoricalMergeError, HistoricalMergeFailure, HistoricalMergeInputs,
    HistoricalMergeNotEvaluable, HistoricalProjectEvaluation, ManifestConflict, ManifestMerge,
    MergeConflict, MergeError, MergeEvidence, MergeFileRefusal, MergeProvenance, MergeRecord,
    MergeRecordError, MergeRecordId, MergeRecordIdParseError, MergeRecordSetMerge, MergeSide,
    MergeSubjectDisposition, MergeSubjectKind, MergeValueEvidence, ProjectMergeEvidence,
    ProjectMergeFindings,
};
pub use tree::{
    FileChange, FileChangeError, FileChangeRefusal, HeldFileWait, ReadError, RejectedFile,
    RejectionReason, RestorationRefused, TreeError, TreeImport, TreeReader, change_file_over,
    change_file_preserving, check_replaceable, read_bounded, read_held_file, read_recovered_file,
    remove_file, remove_leftovers, replace_file, settle_set_aside,
};
pub use version::{FormatError, FormatVersion};

pub use merge::{
    InputMergeEvaluation, ManifestMergeEvaluation, MergeValueEvaluation, PolicyMergeEvaluation,
    SelectionMergeEvaluation,
};

pub use codec::RecordFileError;

pub use conflict::{ConflictFile, ConflictFileError, ConflictPath, ConflictPathError};
pub use conflict::{
    MergeResolution, MergeReview, MergeReviewError, MergeReviewFile, MergeReviewFileError,
    MergeReviewPath, MergeReviewPathError,
};

pub use conflict::{ConflictReviewRevision, ConflictReviewRevisionParseError, ExaminedTerm};
