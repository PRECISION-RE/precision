//! Immutable structural views with caller-controlled traversal.

#![forbid(unsafe_code)]

pub use source::{
    Buffered, BufferedConsumption, BufferedModelError, BufferedNormalization,
    BufferedOperationError, BufferedSource, BufferedSourceConstruction, BufferedSourceError,
    BufferedSourceModel, LocalScratchFrame, LocalScratchPreparation, OwnedAcquisitionResult,
    OwnedSource, ReleaseToken, ScopedSourceScratchReceipt, ScratchAccount, ScratchGrant,
    ScratchRefusal, SourceContext, SourceContract, SourceDiagnosticCause, SourceDiagnosticCustody,
    SourceDiagnosticFinalizationError, SourceDiagnosticLease, SourceDiagnosticParts,
    SourceDiagnosticPreparation, SourceDiagnosticPreparationError, SourceDiagnosticTraversal,
    SourceDiagnosticVisitor, SourcePublicationLoan, SourceScratchLedger, SourceScratchReceipt,
    acquire_owned_source, acquire_source, push_charged, reference_source,
};

pub use source::{SourceStagingError, StagedSource, project_model_staged_source, stage_source};

mod source;
mod traversal;

#[doc(hidden)]
pub use traversal::root_scope::with_occurrence as with_source_occurrence;
pub use traversal::{
    CharacterVisitor, MemberVisitor, NodeVisitor, Projection, ProjectionError,
    ProjectionVisitError, RepresentedMemberVisitor, RepresentedValue, WireCharacters, WireNode,
    WireObject, WireSequence, WireText, WireValue, project, projection_checkpoint,
    projection_checkpoint_after, try_project, try_project_character_text_in, try_project_in,
    try_project_utf8_text_in, try_visit_characters, try_visit_elements, try_visit_elements_in,
    try_visit_members, try_visit_members_in, try_visit_represented_members,
    try_visit_represented_members_in, try_visit_text, try_visit_text_in, visit_child,
    visit_child_in,
};

pub use source::{
    SourceNode, SourceNumber, SourceObject, SourceProjectionBootstrap, SourceSequence,
    SourceSequenceAdvance, SourceSequenceResume, SourceValue, SourceVisitor,
    checked_workspace_size, project_source, project_source_in, try_project_local_source,
    visit_source_child,
};

pub use source::{
    CheckedIntegerError, CollectionSourceError, DirectSourceValidation, ModelOperation,
    ModelVisitor, ScalarSourceError, SourceFailureClass, SourceModel, SourceShape,
    SourceShapeError, source_integer, visit_source_sequence, visit_source_sequence_in,
};

pub use source::{
    ModelProjectionError, buffered_model_factory_bytes, check_direct_model,
    model_acquired_factory_bytes, model_projection_checkpoint, model_source_factory_bytes,
    model_staged_factory_bytes, prepare_acquired_model, prepare_buffered_model,
    prepare_model_source, prepare_staged_model, project_buffered_model_source,
    project_model_acquired_source, project_model_source,
};

pub use source::{
    AcquiredModelSource, BufferedModelSource, DirectModelSource, ModelProjectionBootstrap,
    StagedModelSource,
};

pub use source::{
    DeclaredSourceMember, IndexedElementPreparation, IndexedMemberPreparation,
    try_visit_source_elements, try_visit_source_members, visit_declared_members,
    visit_source_element_identities, visit_source_member_identities, visit_source_members,
};

pub use source::{
    AcquiredSourcePosition, SourceMemberSlots, SourceOccurrence, SourcePosition, SourceReplay,
};

pub use source::SourceReplayToken;

pub use source::{
    SourceChildResume, SourceMemberResume, SourceObjectProvider, SourceProvider, SourceReplayError,
    SourceSequenceProvider, source_object_root, source_sequence_root,
};

pub use source::{
    ArrayModelError, InlineOrderedSetSource, OrderedSetModelError, SequenceModelError,
};

pub use source::{CanonicalSequence, CanonicalSequenceError};

pub use source::{
    ConstructionCapacityError, ConstructionContext, SourceConstruction,
    construct_model_member_into, construct_model_value, construct_model_value_into,
    construct_model_value_into_context, extend_source_sequence, with_constructed_model_value,
};

pub use source::{
    project_model_value, project_represented_sequence, visit_represented_model_member,
    visit_represented_value, visit_source_member_occurrences, visit_source_member_occurrences_in,
    visit_source_member_occurrences_in_with_capture,
};

pub use source::ObjectModelError;

pub use source::{visit_source_element_occurrences, visit_source_element_occurrences_in};

pub use source::SourceDefault;
pub use source::{
    AcquiredModelVisit, BufferedAcquisitionError, BufferedText, DirectModelVisit, LocalModelAction,
    ModelVisitBootstrap, ModelVisitConsumer, ModelVisitError, ModelVisitReporter,
    TaggedSourceError, ValueModelVisit, acquire_tagged_source, acquire_tagged_source_with_state_in,
    acquired_model_visit_factory_bytes, direct_model_visit_factory_bytes,
    prepare_acquired_model_visit, prepare_direct_model_visit, prepare_value_model_visit,
    try_project_local_acquired_model_source, try_project_local_acquired_model_value,
    try_project_local_model_action, try_project_local_model_source, try_project_local_model_value,
    try_project_local_model_value_with_buffered_text, try_project_model_acquired_source,
    try_project_model_source, try_project_model_source_with_reporting, try_project_model_value,
    value_model_visit_factory_bytes, with_buffered_tagged_source,
    with_buffered_tagged_source_with_state_in,
};
pub use traversal::{FieldOmission, omits_field, omits_field_in};
pub use traversal::{
    SelectedFailure, TypedFailureBoundaryError, TypedFailureCapture, select_failure,
    with_typed_failure_scope, with_typed_failure_state,
};

pub use source::{
    SourceFieldVisitError, visit_source_field_occurrences, visit_source_field_occurrences_in,
    visit_source_field_occurrences_in_with_capture,
};
