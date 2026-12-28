mod staged;
#[cfg(test)]
pub(crate) mod test_support;
pub use error::SourceStagingError;
pub use staged::{StagedSource, stage_source};

mod buffered;
mod buffered_normalization;
pub use buffered::{
    Buffered, BufferedConsumption, BufferedSource, BufferedSourceConstruction, BufferedSourceModel,
    OwnedAcquisitionResult, OwnedSource, SourceContract, acquire_owned_source, acquire_source,
    reference_source,
};
pub use buffered_normalization::BufferedNormalization;
pub use error::{BufferedModelError, BufferedOperationError};

mod buffered_occurrence;
mod scoped_fallible_replay;
pub use error::{BufferedAcquisitionError, BufferedSourceError};

mod container_projection;
pub use container_projection::{
    acquire_tagged_source, acquire_tagged_source_with_state_in, with_buffered_tagged_source,
    with_buffered_tagged_source_with_state_in,
};
pub use error::TaggedSourceError;
mod projection;
mod root_projection_preparation;
mod value_consumer;
mod workspace_size;
pub use workspace_size::checked_workspace_size;
mod source_node;
mod source_number;
mod source_object;
mod source_sequence;
mod source_value;
mod source_visitor;

pub use projection::{
    SourceProjectionBootstrap, project_source, project_source_in, try_project_local_source,
    visit_source_child,
};
pub use source_node::SourceNode;
pub use source_number::SourceNumber;
pub use source_object::SourceObject;
pub use source_sequence::{SourceSequence, SourceSequenceAdvance, SourceSequenceResume};
pub use source_value::SourceValue;
pub use source_visitor::SourceVisitor;

mod error;
mod model_visitor;
mod sequence;
mod source_failure_class;
mod source_integer;
mod source_model;
mod source_shape;
pub use error::{CheckedIntegerError, CollectionSourceError, ScalarSourceError, SourceShapeError};
pub use model_visitor::ModelVisitor;
pub use sequence::{visit_source_sequence, visit_source_sequence_in};
pub use source_failure_class::SourceFailureClass;
pub use source_integer::source_integer;
pub use source_model::{DirectSourceValidation, SourceModel};
pub use source_shape::SourceShape;

mod model_operation;
mod model_projection;
pub use model_operation::{ConstructionContext, ModelOperation};
mod model_operation_preparation;
mod model_projection_bootstrap;
mod model_protocol_producer;
pub use model_projection_bootstrap::{
    AcquiredModelSource, BufferedModelSource, DirectModelSource, ModelProjectionBootstrap,
    StagedModelSource,
};
mod represented_model_member;
mod represented_sequence;
mod represented_value;
pub use error::ModelProjectionError;
pub use model_projection::{
    buffered_model_factory_bytes, check_direct_model, model_acquired_factory_bytes,
    model_projection_checkpoint, model_source_factory_bytes, model_staged_factory_bytes,
    prepare_acquired_model, prepare_buffered_model, prepare_model_source, prepare_staged_model,
    project_buffered_model_source, project_model_acquired_source, project_model_source,
    project_model_staged_source,
};
pub use represented_model_member::visit_represented_model_member;
pub use represented_sequence::project_represented_sequence;
pub use represented_value::visit_represented_value;

mod checked_integer;
mod collection_state;
mod members;
pub use members::visit_source_members;

mod acquired_source_position;
mod source_occurrence;
pub use acquired_source_position::AcquiredSourcePosition;
mod publication_loan;
mod source_diagnostic_cause;
mod source_diagnostic_custody;
mod source_position;
mod source_scratch;
pub(crate) use publication_loan::PublicationScope;
pub use publication_loan::SourcePublicationLoan;
mod source_scratch_receipt;
pub use source_diagnostic_cause::{
    SourceDiagnosticCause, SourceDiagnosticLease, SourceDiagnosticPreparation,
    SourceDiagnosticPreparationError, SourceDiagnosticTraversal,
};
pub use source_diagnostic_custody::{
    SourceDiagnosticCustody, SourceDiagnosticFinalizationError, SourceDiagnosticParts,
    SourceDiagnosticVisitor,
};
pub use source_scratch::{
    LocalScratchFrame, LocalScratchPreparation, ReleaseToken, ScratchAccount, ScratchGrant,
    ScratchRefusal, SourceContext, push_charged,
};
pub use source_scratch_receipt::{
    ScopedSourceScratchReceipt, SourceScratchLedger, SourceScratchReceipt,
};
mod source_replay;
pub use source_occurrence::{SourceMemberSlots, SourceOccurrence};
pub use source_position::SourcePosition;
pub use source_replay::SourceReplay;

mod source_replay_token;
pub use source_replay_token::SourceReplayToken;

mod replay_sealed;
mod scoped_replay;
mod source_object_provider;
mod source_provider;
mod source_roots;
mod source_sequence_provider;
pub use error::SourceReplayError;
pub use source_object_provider::{SourceChildResume, SourceMemberResume, SourceObjectProvider};
pub use source_provider::SourceProvider;
pub use source_roots::{source_object_root, source_sequence_root};
pub use source_sequence_provider::SourceSequenceProvider;

mod canonical_sequence;
pub use canonical_sequence::CanonicalSequence;
pub use error::CanonicalSequenceError;

mod array_source;
mod inline_ordered_set;
mod option_source;
mod ordered_set_source;
mod present_option;
mod scalar_models;
mod sequence_source;
mod string_source;
mod unit_source;
pub use error::{ArrayModelError, OrderedSetModelError, SequenceModelError};
pub use inline_ordered_set::InlineOrderedSetSource;

mod member_occurrences;
mod model_visit;
pub use error::ModelVisitError;
pub use model_visit::{
    AcquiredModelVisit, BufferedText, DirectModelVisit, LocalModelAction, ModelVisitBootstrap,
    ModelVisitConsumer, ModelVisitReporter, ValueModelVisit, acquired_model_visit_factory_bytes,
    direct_model_visit_factory_bytes, prepare_acquired_model_visit, prepare_direct_model_visit,
    prepare_value_model_visit, try_project_local_acquired_model_source,
    try_project_local_acquired_model_value, try_project_local_model_action,
    try_project_local_model_source, try_project_local_model_value,
    try_project_local_model_value_with_buffered_text, try_project_model_acquired_source,
    try_project_model_source, try_project_model_source_with_reporting, try_project_model_value,
    value_model_visit_factory_bytes,
};

mod model_entrance;
pub(crate) use model_entrance::ModelEntrance;

mod model_source_value;
pub use member_occurrences::{
    visit_source_member_occurrences, visit_source_member_occurrences_in,
    visit_source_member_occurrences_in_with_capture,
};
pub use model_source_value::project_model_value;

mod source_construction;
pub use source_construction::SourceConstruction;

mod construct_model_value;
mod construction_capacity;

mod option_construction;
mod sequence_construction;
pub use construct_model_value::{
    construct_model_member_into, construct_model_value, construct_model_value_into,
    construct_model_value_into_context, with_constructed_model_value,
};
pub use construction_capacity::ConstructionCapacityError;
pub use sequence_construction::extend_source_sequence;

pub use error::ObjectModelError;

mod indexed_source_visitation;
mod occurrence_visitation;
pub use occurrence_visitation::{
    DeclaredSourceMember, IndexedElementPreparation, IndexedMemberPreparation,
    try_visit_source_elements, try_visit_source_members, visit_declared_members,
    visit_source_element_identities, visit_source_member_identities,
};

mod element_occurrences;
pub use element_occurrences::{
    visit_source_element_occurrences, visit_source_element_occurrences_in,
};

mod defaults;
pub use defaults::SourceDefault;

mod field_occurrences;
pub use error::SourceFieldVisitError;
pub use field_occurrences::{
    visit_source_field_occurrences, visit_source_field_occurrences_in,
    visit_source_field_occurrences_in_with_capture,
};
