//! The bounded validation of a stored row against its source model, before any owned value is built from it.

mod checked;
mod claim_id;
mod consumer_stop;
pub(super) mod field_failure;
mod read_refusal;

#[cfg(test)]
pub(super) use checked::open_stored_checked;
use checked::prepare_model_cause_as;
pub(crate) use checked::with_row_checked;
pub(super) use checked::{
    CanonicalRowOpener, CheckedRow, checked_replay_source_failure, open_stored_checked_with,
    prepare_model_cause, traverse_stored_model, with_verified_row_replay,
};
#[cfg(test)]
use claim_id::read_checked_claim_id;
pub(super) use claim_id::{
    ClaimIndexRead, ClaimReadResult, parse_stored_claim_id, read_checked_claim_id_in,
    read_checked_claim_index, read_exact_claim_index_in_backend_reply,
};
pub(super) use consumer_stop::ConsumerStop;
use read_refusal::ReplayRefusal;
pub(in crate::derived) use read_refusal::StoredReadRefusal;

use precision_project_format::{
    CanonicalStoredRoot, CanonicalStoredRootMembers, EmissionMode, ModelSourceError, SourceError,
    StoredRootError, is_canonical_stored_virtual_address, open_stored_object, open_stored_root,
};
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_wire_model::{SourceContext, SourceModel, WireValue, projection_checkpoint};
use std::ops::ControlFlow;

use super::cursor::namespace_from_digest;
use super::keys::NAMESPACE_KEY_LEN;
use crate::derived::DerivedError;
use crate::schema::FamilyGeneration;
use precision_claims::NamespaceId;

/// Initial JSON syntax failure read at the verified producing-attestation key.
#[derive(Debug, thiserror::Error)]
#[error("the producing attestation of {namespace:?} in family {generation:?} has invalid syntax")]
pub struct StoredAttestationSyntax {
    namespace: NamespaceId,
    generation: FamilyGeneration,
    #[source]
    original: StoredRootError<std::convert::Infallible, std::convert::Infallible>,
}

impl StoredAttestationSyntax {
    /// Original initial parser refusal.
    #[must_use]
    pub const fn original(
        &self,
    ) -> &StoredRootError<std::convert::Infallible, std::convert::Infallible> {
        &self.original
    }

    pub(crate) const fn owner(&self) -> (&NamespaceId, &FamilyGeneration) {
        (&self.namespace, &self.generation)
    }
}

/// Initial syntax refusal at an exact logical namespace control key.
#[derive(Debug, thiserror::Error)]
#[error("the control of {namespace:?} in family {generation:?} has invalid syntax")]
pub struct StoredControlSyntax {
    namespace: NamespaceId,
    generation: FamilyGeneration,
    #[source]
    original: StoredRootError<std::convert::Infallible, std::convert::Infallible>,
}

impl StoredControlSyntax {
    /// Original initial parser refusal.
    #[must_use]
    pub const fn original(
        &self,
    ) -> &StoredRootError<std::convert::Infallible, std::convert::Infallible> {
        &self.original
    }

    pub(crate) const fn owner(&self) -> (&NamespaceId, &FamilyGeneration) {
        (&self.namespace, &self.generation)
    }
}

/// Scope of an attestation whose complete producing key has been verified.
#[derive(Clone, Copy)]
pub(super) struct AttestationSourceOwner<'a> {
    pub(super) namespace: &'a [u8; NAMESPACE_KEY_LEN],
    pub(super) generation: FamilyGeneration,
}

/// Validates ordinal item kinds within the caller's existing source account.
///
/// Claims retain their separate identifier, owner and admitted-content validation.
///
/// # Errors
/// Original source, canonicality or resource refusal.
pub(super) fn validate_ordinal_in(
    kind: super::RowKind,
    bytes: &[u8],
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<ControlFlow<()>, DerivedError> {
    use precision_binary_model::VirtualAddress;
    use precision_claims::{NativeQualificationRefusal, NativeReference, NativeReturnQuery};

    match kind {
        super::RowKind::Claim => Ok(ControlFlow::Continue(())),
        super::RowKind::Read => validate_read_observation_in(bytes, memory),
        super::RowKind::Reference => open_row_via(|| {
            open_stored_object::<NativeReference, _, 6>(bytes, EmissionMode::Record, memory)
        })
        .map(|outcome| outcome.map_continue(drop)),
        super::RowKind::ReturnRead => match is_canonical_stored_virtual_address(bytes, memory)
            .map_err(replay_source_failure)?
        {
            ControlFlow::Continue(true) => Ok(ControlFlow::Continue(())),
            ControlFlow::Continue(false) => validate_row_in::<VirtualAddress>(bytes, memory),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        },
        super::RowKind::ReturnQuery => open_row_via(|| {
            open_stored_object::<NativeReturnQuery, _, 2>(bytes, EmissionMode::Record, memory)
        })
        .map(|outcome| outcome.map_continue(drop)),
        super::RowKind::Refusal => open_row_via(|| {
            open_stored_object::<NativeQualificationRefusal, _, 2>(
                bytes,
                EmissionMode::Record,
                memory,
            )
        })
        .map(|outcome| outcome.map_continue(drop)),
    }
}

/// Validates the stored read observation in the existing catalogue account.
pub(super) fn validate_read_observation_in(
    bytes: &[u8],
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<ControlFlow<()>, DerivedError> {
    use precision_claims::ReadObservation;

    open_row_via(|| {
        open_stored_object::<ReadObservation, _, 2>(bytes, EmissionMode::Record, memory)
    })
    .map(|outcome| outcome.map_continue(drop))
}

/// Consumes a validated canonical row inside the caller's retained-memory account.
///
/// The consumer admits its retained projections through the original source context.
///
/// # Errors
/// Original canonical source failure, or the separate consumer failure.
pub(crate) fn with_row<Root: SourceModel, Visitor>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    visit: impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
) -> Result<ControlFlow<(), Result<(), Visitor>>, DerivedError>
where
    Root::Error: std::error::Error + Send + Sync + 'static,
{
    inspect_row::<Root, _, Visitor>(bytes, memory, visit)
        .map(|outcome| outcome.map_continue(|(_, result)| result))
}

/// Reopens the typed view and returns its original verified source.
pub(super) fn inspect_row<'source, 'workspace, 'resources, Root: SourceModel, A, Visitor>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    visit: impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
) -> Result<
    ControlFlow<(), RowInspection<'source, 'workspace, 'resources, A, Root, Visitor>>,
    DerivedError,
>
where
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let callback_bytes = size_of_val(&visit) as u64;
    let callback = memory.reserve(callback_bytes);
    if projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _callback = callback.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(row) = open_row::<Root, A>(bytes, memory)? else {
        return Ok(ControlFlow::Break(()));
    };
    let outcome = replay_row_in(&row, visit)?;
    Ok(outcome.map_continue(|result| (row, result)))
}

type RowInspection<'source, 'workspace, 'resources, A, Root, Visitor> = (
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    Result<(), Visitor>,
);

fn replay_row_in<Root: SourceModel, A, Visitor>(
    row: &CanonicalStoredRoot<'_, '_, '_, A, Root>,
    visit: impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
) -> Result<ControlFlow<(), Result<(), Visitor>>, DerivedError>
where
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    replay_source_in::<Root, A, Visitor, DerivedError>(row.memory(), visit, |replay| {
        row.replay(&mut |context, value| replay(context, value))
    })
}

/// Outcome of a replay: stopped, or completed with the reply of its visitor.
type ReplayOutcome<Visitor> = ControlFlow<(), Result<(), Visitor>>;

pub(super) fn replay_member_in<Member: SourceModel, A, Visitor, const N: usize>(
    members: &CanonicalStoredRootMembers<'_, '_, '_, '_, A, N>,
    selected: usize,
    visit: impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
) -> Result<ReplayOutcome<Visitor>, StoredReadRefusal<A::Error>>
where
    Member::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    replay_source_in::<Member, A, Visitor, StoredReadRefusal<A::Error>>(
        members.memory(),
        visit,
        |replay| {
            members
                .replay::<Member, _>(selected, &mut |context, value| replay(context, value))
                .map(|projected| projected.unwrap_or(precision_wire_model::Projection::Stopped))
        },
    )
}

type ReplayVisitor<'scope> = dyn FnMut(
        &SourceContext<'_>,
        &dyn WireValue,
    ) -> Result<ControlFlow<()>, consumer_stop::ConsumerStop>
    + 'scope;

fn replay_source_in<Root: SourceModel, A, Visitor, Refusal>(
    memory: &ScopedMemory<'_, A>,
    mut visit: impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
    replay: impl FnOnce(
        &mut ReplayVisitor<'_>,
    ) -> Result<
        precision_wire_model::Projection,
        ModelSourceError<A::Error, Root::Error, consumer_stop::ConsumerStop>,
    >,
) -> Result<ControlFlow<(), Result<(), Visitor>>, Refusal>
where
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Refusal: ReplayRefusal<A::Error>,
{
    let returning = size_of::<Result<ControlFlow<(), Result<(), Visitor>>, Refusal>>();
    let selecting = size_of::<std::cell::RefCell<Option<Refusal>>>();
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Option<Visitor>>(),
            size_of::<Result<ControlFlow<()>, Visitor>>(),
            size_of::<precision_wire_model::TypedFailureCapture>(),
            returning.max(selecting),
            size_of_val(&replay),
            size_of::<&mut ReplayVisitor<'_>>(),
        ],
    )?;
    let reception = memory.reserve(bytes);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _reception = reception.map_err(Refusal::admission)?;
    precision_wire_model::with_typed_failure_scope(|capture| {
        let ControlFlow::Continue(cause) = prepare_model_cause_as::<Root::Error, _, Refusal>(
            memory,
            capture,
            Root::visit_source_failure_diagnostics,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut failure = None;
        let outcome = replay(&mut |context, value| match visit(context, value) {
            Ok(flow) => Ok(flow),
            Err(source) => {
                failure = Some(source);
                Err(consumer_stop::ConsumerStop)
            }
        });
        match outcome {
            Ok(precision_wire_model::Projection::Completed) => Ok(ControlFlow::Continue(Ok(()))),
            Ok(precision_wire_model::Projection::Stopped) => Ok(ControlFlow::Break(())),
            Err(ModelSourceError::Visitor {
                source: consumer_stop::ConsumerStop,
            }) => {
                let cause = failure.ok_or_else(Refusal::unreported)?;
                Ok(ControlFlow::Continue(Err(cause)))
            }
            Err(ModelSourceError::Source { source }) => match capture.capture() {
                Ok(true) => Err(Refusal::replay(source)),
                Ok(false) => Ok(ControlFlow::Break(())),
                Err(source) => Err(source.into()),
            },
            Err(ModelSourceError::Domain { source }) => match capture.capture() {
                Ok(true) => Err(Refusal::retained(
                    Root::classify_source_failure(&source),
                    cause.retain(source),
                )),
                Ok(false) => Ok(ControlFlow::Break(())),
                Err(source) => Err(source.into()),
            },
        }
    })
    .map_err(|source| match source {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => Refusal::unreported(),
    })
}

/// Preserves resource admission separately from stored source damage.
pub(super) fn source_failure<
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
>(
    error: SourceError<Admission, std::convert::Infallible>,
) -> DerivedError {
    StoredReadRefusal::initial(error).into()
}

/// Retains the original typed stored-row cause.
pub(crate) fn row_failure(error: impl std::error::Error + Send + Sync + 'static) -> DerivedError {
    let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(error);
    DerivedError::StoredRow(boxed.into())
}

/// Preserves a source refusal raised after successful validation.
pub(in crate::derived) fn replay_source_failure<
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
>(
    source: SourceError<Admission, std::convert::Infallible>,
) -> DerivedError {
    StoredReadRefusal::replay(source).into()
}

/// Retains a source inspection that cannot establish stored damage.
pub(crate) fn source_inspection_failure(
    classification: precision_wire_model::SourceFailureClass,
    error: impl std::error::Error + Send + Sync + 'static,
) -> DerivedError {
    let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(error);
    DerivedError::SourceInspection {
        classification,
        source: boxed.into(),
    }
}

/// Canonical row validation inside the caller's existing retained-memory account.
pub(super) fn validate_row_in<Root: SourceModel>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<ControlFlow<()>, DerivedError>
where
    Root::Error: std::error::Error + Send + Sync + 'static,
{
    open_row::<Root, _>(bytes, memory).map(|outcome| outcome.map_continue(drop))
}

/// Opens a canonical typed row and releases the validation projection before returning.
pub(super) fn open_row<'source, 'workspace, 'resources, Root, A>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
) -> Result<
    ControlFlow<(), CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>>,
    DerivedError,
>
where
    Root: SourceModel,
    Root::Error: std::error::Error + Send + Sync + 'static,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    open_row_via(|| open_stored_root::<Root, _>(bytes, EmissionMode::Record, memory))
}

pub(super) fn open_row_via<Admission, Model, Output>(
    open: impl FnOnce() -> Result<ControlFlow<(), Output>, StoredRootError<Admission, Model>>,
) -> Result<ControlFlow<(), Output>, DerivedError>
where
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
    Model: std::error::Error + Send + Sync + 'static,
{
    open_row_read(open).map_err(Into::into)
}

pub(super) fn open_row_read<Admission, Model, Output>(
    open: impl FnOnce() -> Result<ControlFlow<(), Output>, StoredRootError<Admission, Model>>,
) -> Result<ControlFlow<(), Output>, StoredReadRefusal<Admission>>
where
    Admission: std::error::Error + Send + Sync + 'static,
    Model: std::error::Error + Send + Sync + 'static,
{
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    #[cfg(feature = "test-support")]
    crate::stack_probe::observe_entry();
    match open() {
        Ok(outcome) => Ok(outcome),
        Err(StoredRootError::NotCanonical) => Err(StoredReadRefusal::NonCanonical),
        Err(StoredRootError::Source { source }) => Err(StoredReadRefusal::initial(source)),
        Err(StoredRootError::ReplaySource { source }) => Err(StoredReadRefusal::replay(source)),
        Err(other) => Err(StoredReadRefusal::row(other)),
    }
}

/// A control syntax refusal is attributable only at its checked original key.
pub(super) fn open_control_row<Admission, Model, Output>(
    open: impl FnOnce() -> Result<ControlFlow<(), Output>, StoredRootError<Admission, Model>>,
    owner: Option<(&[u8; NAMESPACE_KEY_LEN], FamilyGeneration)>,
) -> Result<ControlFlow<(), Output>, DerivedError>
where
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
    Model: std::error::Error + Send + Sync + 'static,
{
    open_row_with_source_failure(open, |source| {
        let syntax = matches!(
            source,
            SourceError::Lexical { .. } | SourceError::Grammar(_)
        );
        match (owner, source_failure(source)) {
            (Some((key, generation)), DerivedError::StoredSource(original)) if syntax => {
                DerivedError::StoredControlSyntax(StoredControlSyntax {
                    namespace: namespace_from_digest(key),
                    generation,
                    original,
                })
            }
            (_, original) => original,
        }
    })
}

/// Opens an attestation after verifying its complete key and producing binding.
pub(super) fn open_bound_attestation<'source, 'workspace, 'resources, A>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    owner: Option<AttestationSourceOwner<'_>>,
) -> Result<
    ControlFlow<
        (),
        CanonicalStoredRoot<
            'source,
            'workspace,
            'resources,
            A,
            precision_resource_bounds::RunAttestation,
        >,
    >,
    DerivedError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    open_row_with_source_failure(
        || {
            open_stored_root::<precision_resource_bounds::RunAttestation, _>(
                bytes,
                EmissionMode::Record,
                memory,
            )
        },
        |source| {
            // Separate a refusal issued by the initial parser before an admission
            // error can be converted into a derived error with the same cause.
            let syntax = matches!(
                source,
                SourceError::Lexical { .. } | SourceError::Grammar(_)
            );
            match (owner, source_failure(source)) {
                (Some(owner), DerivedError::StoredSource(original)) if syntax => {
                    DerivedError::StoredAttestationSyntax(StoredAttestationSyntax {
                        namespace: namespace_from_digest(owner.namespace),
                        generation: owner.generation,
                        original,
                    })
                }
                (_, original) => original,
            }
        },
    )
}

fn open_row_with_source_failure<Admission, Model, Output>(
    open: impl FnOnce() -> Result<ControlFlow<(), Output>, StoredRootError<Admission, Model>>,
    initial_source_failure: impl FnOnce(
        SourceError<Admission, std::convert::Infallible>,
    ) -> DerivedError,
) -> Result<ControlFlow<(), Output>, DerivedError>
where
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
    Model: std::error::Error + Send + Sync + 'static,
{
    if projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    #[cfg(feature = "test-support")]
    crate::stack_probe::observe_entry();
    match open() {
        Ok(outcome) => Ok(outcome),
        Err(StoredRootError::NotCanonical) => Err(DerivedError::NonCanonical),
        Err(StoredRootError::Source { source }) => Err(initial_source_failure(source)),
        Err(StoredRootError::ReplaySource { source }) => Err(replay_source_failure(source)),
        Err(other) => Err(row_failure(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derived::tests::support::{ordinal_rows, reference_with_bytes};
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn replay_preserves_the_classification_of_a_converted_admission_failure() {
        #[derive(Debug, thiserror::Error)]
        #[error("custom resource refusal")]
        struct Admission;

        impl From<Admission> for DerivedError {
            fn from(_: Admission) -> Self {
                Self::StoredSource(StoredRootError::Source {
                    source: SourceError::InvalidOffset {
                        offset: 2,
                        length: 1,
                    },
                })
            }
        }

        let admission = || SourceError::Admission {
            offset: 0,
            source: Admission,
        };
        assert!(matches!(
            source_failure(admission()),
            DerivedError::StoredSource(StoredRootError::Source {
                source: SourceError::InvalidOffset {
                    offset: 2,
                    length: 1
                }
            },)
        ));
        assert!(matches!(
            replay_source_failure(admission()),
            DerivedError::SourceReplay(StoredRootError::Source {
                source: SourceError::InvalidOffset {
                    offset: 2,
                    length: 1
                }
            },)
        ));
    }

    #[test]
    fn return_read_address_validates_with_bounded_scratch_and_preserves_rejections() {
        use crate::derived::storage::RowKind;
        use precision_binary_model::VirtualAddress;

        let bounds = ResourceBounds::builder().pass_memory_bytes(512).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for address in [0, u64::MAX] {
            let record =
                precision_project_format::encode_record(&VirtualAddress::new(address)).unwrap();
            assert_eq!(
                validate_ordinal_in(RowKind::ReturnRead, &record, &memory).unwrap(),
                ControlFlow::Continue(())
            );
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);

        let zero = ResourceBounds::builder().pass_memory_bytes(0).build();
        let no_scratch = ScopedMemory::new(&zero);
        for malformed in [b"\"".as_slice(), b"\"0\" 1"] {
            assert_eq!(
                is_canonical_stored_virtual_address(malformed, &no_scratch).unwrap(),
                ControlFlow::Continue(false)
            );
        }

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for rejected in [b"\"01\"".as_slice(), b"\"0\" ", b"\"18446744073709551616\""] {
            let original = validate_row_in::<VirtualAddress>(rejected, &memory).unwrap_err();
            let selected = validate_ordinal_in(RowKind::ReturnRead, rejected, &memory).unwrap_err();
            assert_eq!(
                std::mem::discriminant(&selected),
                std::mem::discriminant(&original)
            );
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn inconclusive_source_inspection_preserves_its_cause_and_prevents_damage_attribution() {
        use std::error::Error;

        let cause = std::io::Error::from(std::io::ErrorKind::InvalidData);
        let refusal =
            source_inspection_failure(precision_wire_model::SourceFailureClass::Unknown, cause);
        assert!(refusal.prevents_damage_attribution());
        assert!(!refusal.is_resource_refusal());
        assert!(
            refusal
                .source()
                .and_then(|cause| cause.downcast_ref::<std::io::Error>())
                .is_some()
        );
    }

    #[test]
    fn unknown_model_refusal_cannot_enter_stored_damage_attribution() {
        struct UnknownModel;
        impl precision_wire_model::SourceModel for UnknownModel {
            type Error = std::io::Error;
            fn visit_source_failure_diagnostics(
                _: &mut Self::Error,
                _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
            {
                Ok(ControlFlow::Continue(()))
            }

            fn with_source(
                _: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
                _: precision_wire_model::SourceNode<'_>,
                _: &mut precision_wire_model::ModelVisitor<'_>,
            ) -> Result<precision_wire_model::Projection, Self::Error> {
                panic!("the test inspects an existing refusal")
            }
        }

        let source = precision_project_format::StoredRootError::Model {
            source: std::io::Error::from(std::io::ErrorKind::InvalidData),
        };
        let refusal = checked::stored_failure::<ResourceBounds, UnknownModel>(source);
        let crate::JournalError::Derived(refusal) = refusal else {
            panic!("expected the original derived refusal")
        };
        assert!(matches!(
            &refusal,
            DerivedError::SourceInspection {
                classification: precision_wire_model::SourceFailureClass::Unknown,
                ..
            }
        ));
        assert!(refusal.prevents_damage_attribution());
        assert!(!refusal.is_resource_refusal());
    }

    #[test]
    fn validation_inspection_reentry_observes_selected_original_model_failure() {
        #[derive(Debug)]
        struct RefusingModel;
        impl precision_wire_model::SourceModel for RefusingModel {
            type Error = std::io::Error;
            fn visit_source_failure_diagnostics(
                _: &mut Self::Error,
                _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
            {
                Ok(ControlFlow::Continue(()))
            }

            fn classify_source_failure(
                _: &Self::Error,
            ) -> precision_wire_model::SourceFailureClass {
                assert!(matches!(
                    precision_wire_model::projection_checkpoint(),
                    Ok(ControlFlow::Break(()))
                ));
                precision_wire_model::SourceFailureClass::Unknown
            }

            fn with_source(
                _: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
                _: precision_wire_model::SourceNode<'_>,
                _: &mut precision_wire_model::ModelVisitor<'_>,
            ) -> Result<precision_wire_model::Projection, Self::Error> {
                Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
            }
        }

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(1).unwrap();
        let refusal =
            open_stored_checked::<RefusingModel, _>(b"null", &memory, &|| Ok(())).unwrap_err();
        assert!(matches!(
            &refusal,
            crate::JournalError::Derived(DerivedError::InitialStoredModelInspection {
                classification: precision_wire_model::SourceFailureClass::Unknown,
                ..
            })
        ));
        assert!(memory.retained_bytes() > 1);
        drop(refusal);
        assert_eq!(memory.retained_bytes(), 1);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn validation_inspection_preserves_an_earlier_typed_stop_before_checkpoint() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let calls = std::cell::Cell::new(0);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let checkpoint = || {
                calls.set(calls.get() + 1);
                Ok(())
            };
            let projected = open_stored_checked::<bool, _>(b"null", &memory, &checkpoint).unwrap();
            assert!(projected.is_break());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stored_claim_validation_rejects_invalid_nested_storage() {
        use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
        use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
        use precision_claims::{
            Claim, ClaimContent, ConventionAssertion, Element, EvidenceClass, FactValue, Producer,
            ProducerName, ProducerVersion, SourceClass,
        };
        use std::error::Error;

        let assertion: ConventionAssertion = serde_json::from_str(r#"{"component":"parameter_location","index":0,"storage":{"size":"32","pieces":[{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"32"}}}]}}"#).unwrap();
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").unwrap())
            .author(AuthorName::new("test").unwrap())
            .build();
        let claim = Claim::new(
            ClaimContent::builder()
                .bounds(&ResourceBounds::default())
                .element(Element::new(
                    InputIdentity::of_content(b"image"),
                    StageAddress::RuntimeImage(VirtualAddress::new(1)),
                ))
                .value(FactValue::CallingConvention { assertion })
                .source(SourceClass::HumanDecision)
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("test").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .attribution(TrackingLevel::Complete.project(&record))
                .evidence(EvidenceClass::Exact)
                .build()
                .unwrap(),
        );
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut canonical = precision_project_format::encode_record(&claim).unwrap();
        assert_eq!(
            read_checked_claim_id(&canonical, &memory, &|| Ok(())).unwrap(),
            ControlFlow::Continue(claim.id()),
        );
        canonical.push(b' ');
        assert!(matches!(
            read_checked_claim_id(&canonical, &memory, &|| Ok(())),
            Err(crate::JournalError::Derived(DerivedError::NonCanonical)),
        ));
        assert_eq!(memory.retained_bytes(), 0);

        let mut wire = serde_json::to_value(claim).unwrap();
        let size = wire
            .pointer_mut("/content/value/assertion/storage/size")
            .expect("parameter storage size");
        assert_eq!(size.as_str(), Some("32"));
        *size = serde_json::Value::String("0".to_owned());
        let bytes = serde_json::to_vec(&wire).unwrap();
        for compact in [false, true] {
            let refusal = if compact {
                read_checked_claim_id(&bytes, &memory, &|| Ok(())).unwrap_err()
            } else {
                open_stored_checked::<Claim, _>(&bytes, &memory, &|| Ok(())).unwrap_err()
            };
            // A valid object with an invalid nested storage size gives no object-shape proof,
            // even when an exact lookup supplies its key.
            let refusal =
                crate::derived::error::StoredClaimCheck::Index.bind(refusal, &[0; 32], || {
                    panic!("a nested rejection cannot acquire a stored owner")
                });
            let crate::JournalError::Derived(DerivedError::InitialStoredModelInspection {
                classification,
                source: cause,
            }) = refusal
            else {
                panic!("expected the stored claim model refusal")
            };
            assert_eq!(
                classification,
                precision_wire_model::SourceFailureClass::SemanticRejection
            );
            let stored = cause.source().unwrap()
                .downcast_ref::<crate::StoredModelRefusal<<Claim as precision_wire_model::SourceModel>::Error>>()
                .expect("original stored-root model refusal");
            let source = &stored.source;
            assert_eq!(
                <Claim as precision_wire_model::SourceModel>::classify_source_failure(source),
                precision_wire_model::SourceFailureClass::SemanticRejection
            );
            let mut nested: &(dyn Error + 'static) = source;
            loop {
                if let Some(storage) = nested.downcast_ref::<precision_abi::StorageError>() {
                    assert!(matches!(
                        storage,
                        precision_abi::StorageError::ZeroValueSize
                    ));
                    break;
                }
                nested = nested
                    .source()
                    .expect("the original storage-size refusal remains in the cause chain");
            }
            assert!(memory.retained_bytes() > 0);
            drop(cause);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn replay_inspection_preserves_failure_after_successful_canonical_validation() {
        thread_local! { static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
        struct ReplayModel;
        impl precision_wire_model::SourceModel for ReplayModel {
            type Error = std::io::Error;
            fn visit_source_failure_diagnostics(
                _: &mut Self::Error,
                _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
            {
                Ok(ControlFlow::Continue(()))
            }

            fn classify_source_failure(
                _: &Self::Error,
            ) -> precision_wire_model::SourceFailureClass {
                assert!(matches!(
                    precision_wire_model::projection_checkpoint(),
                    Ok(ControlFlow::Break(()))
                ));
                precision_wire_model::SourceFailureClass::SemanticRejection
            }

            fn with_source(
                _: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
                _: precision_wire_model::SourceNode<'_>,
                visitor: &mut precision_wire_model::ModelVisitor<'_>,
            ) -> Result<precision_wire_model::Projection, Self::Error> {
                if VISITS.with(|visits| {
                    let prior = visits.get();
                    visits.set(prior + 1);
                    prior
                }) == 0
                {
                    Ok(visitor(&true).into())
                } else {
                    Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
                }
            }
        }

        VISITS.with(|visits| visits.set(0));
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut calls = 0;
        let refusal = with_row_checked::<ReplayModel, _, std::convert::Infallible>(
            b"true",
            &memory,
            &|| Ok(()),
            |_, _| {
                calls += 1;
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap_err();
        VISITS.with(|visits| assert_eq!(visits.get(), 2));
        let crate::JournalError::Derived(refusal) = refusal else {
            panic!("expected the replay refusal")
        };
        assert!(matches!(
            &refusal,
            DerivedError::SourceInspection {
                classification: precision_wire_model::SourceFailureClass::SemanticRejection,
                ..
            } | DerivedError::RetainedSourceInspection {
                classification: precision_wire_model::SourceFailureClass::SemanticRejection,
                ..
            }
        ));
        assert!(refusal.prevents_damage_attribution());
        assert_eq!(calls, 0);
        assert!(memory.retained_bytes() > 0);
        drop(refusal);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn uncheckpointed_replay_does_not_attribute_a_later_model_failure_as_damage() {
        thread_local! { static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
        struct ReplayModel;
        impl precision_wire_model::SourceModel for ReplayModel {
            type Error = std::io::Error;
            fn visit_source_failure_diagnostics(
                _: &mut Self::Error,
                _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
            {
                Ok(ControlFlow::Continue(()))
            }

            fn with_source(
                _: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
                _: precision_wire_model::SourceNode<'_>,
                visitor: &mut precision_wire_model::ModelVisitor<'_>,
            ) -> Result<precision_wire_model::Projection, Self::Error> {
                if VISITS.with(|visits| {
                    let prior = visits.get();
                    visits.set(prior + 1);
                    prior
                }) == 0
                {
                    Ok(visitor(&true).into())
                } else {
                    Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
                }
            }
        }

        VISITS.with(|visits| visits.set(0));
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let refusal =
            with_row::<ReplayModel, std::convert::Infallible>(b"true", &memory, |_, _| {
                panic!("failed replay reached the consumer")
            })
            .unwrap_err();
        VISITS.with(|visits| assert_eq!(visits.get(), 2));
        assert!(matches!(
            &refusal,
            DerivedError::SourceInspection {
                classification: precision_wire_model::SourceFailureClass::Unknown,
                ..
            } | DerivedError::RetainedSourceInspection {
                classification: precision_wire_model::SourceFailureClass::Unknown,
                ..
            }
        ));
        assert!(refusal.prevents_damage_attribution());
        let mut cause: &(dyn std::error::Error + 'static) = &refusal;
        let original = loop {
            if let Some(source) = cause.downcast_ref::<std::io::Error>() {
                break source;
            }
            cause = cause.source().expect("original replay cause");
        };
        assert_eq!(original.kind(), std::io::ErrorKind::InvalidData);
        assert!(memory.retained_bytes() > 0);
        drop(refusal);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_protocol_failures_are_not_stored_row_damage() {
        let protocol = source_failure::<precision_resource_bounds::ResourceBoundError>(
            SourceError::Projection {
                source: precision_wire_model::ProjectionError::ZeroRoot,
            },
        );
        assert!(matches!(
            &protocol,
            DerivedError::Projection(precision_wire_model::ProjectionError::ZeroRoot)
        ));
        assert!(protocol.is_resource_refusal());

        let missing_cause = source_failure::<precision_resource_bounds::ResourceBoundError>(
            SourceError::UnreportedTypedFailure,
        );
        assert!(matches!(
            &missing_cause,
            DerivedError::StoredSource(StoredRootError::Source {
                source: SourceError::UnreportedTypedFailure,
            })
        ));
        assert!(missing_cause.is_resource_refusal());

        let stopped =
            source_failure::<precision_resource_bounds::ResourceBoundError>(SourceError::Stopped {
                offset: 7,
            });
        assert!(stopped.prevents_damage_attribution());
        let invalid_replay = source_failure::<precision_resource_bounds::ResourceBoundError>(
            SourceError::InvalidOffset {
                offset: 8,
                length: 7,
            },
        );
        assert!(invalid_replay.prevents_damage_attribution());
        let acquisition = source_failure::<precision_resource_bounds::ResourceBoundError>(
            SourceError::Acquisition {
                source: precision_wire_model::BufferedSourceError::Acquisition(
                    precision_wire_model::BufferedAcquisitionError::UnavailableRoot,
                ),
            },
        );
        assert!(acquisition.prevents_damage_attribution());
        let occurrence = source_failure::<precision_resource_bounds::ResourceBoundError>(
            SourceError::Occurrence {
                index: 3,
                source: precision_wire_model::ProjectionError::ZeroRoot,
            },
        );
        assert!(occurrence.prevents_damage_attribution());
    }

    #[test]
    fn grammar_rejection_without_stored_owner_evidence_is_not_damage() {
        let grammar = precision_project_format::GrammarError {
            offset: 3,
            expected: precision_project_format::Expectation::Value,
            found: precision_project_format::SourceKind::End,
        };
        let refusal = source_failure::<precision_resource_bounds::ResourceBoundError>(
            SourceError::Grammar(grammar),
        );
        assert!(refusal.prevents_damage_attribution());
    }

    #[test]
    fn prior_protocol_fault_is_not_reported_as_stored_row_damage() {
        use precision_wire_model::{NodeVisitor, ProjectionError, WireValue};
        use std::cell::RefCell;

        #[derive(Debug)]
        struct ZeroRoot;
        impl WireValue for ZeroRoot {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
        }
        #[derive(Debug)]
        struct Probe<'a> {
            cause: &'a RefCell<Option<DerivedError>>,
            memory: &'a ScopedMemory<'a, ResourceBounds>,
        }
        impl WireValue for Probe<'_> {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                let _ =
                    precision_wire_model::project(&ZeroRoot, &mut |_| ControlFlow::Continue(()));
                *self.cause.borrow_mut() = validate_row_in::<bool>(b"true", self.memory).err();
                ControlFlow::Break(())
            }
        }
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let cause = RefCell::new(None);
        let _ = precision_wire_model::project(
            &Probe {
                cause: &cause,
                memory: &memory,
            },
            &mut |_| ControlFlow::Continue(()),
        );
        let cause = cause.into_inner().expect("protocol fault retained");
        assert!(cause.is_resource_refusal());
        assert!(matches!(
            cause,
            DerivedError::Projection(ProjectionError::ZeroRoot)
        ));
    }

    #[test]
    fn checked_row_retains_the_original_stop_inside_a_valid_source() {
        use std::cell::Cell;

        let bytes = precision_project_format::encode_record(&vec![true; 1024]).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let checkpoints = Cell::new(0);
        let visits = Cell::new(0);
        let refused = with_row_checked::<Vec<bool>, _, std::convert::Infallible>(
            &bytes,
            &memory,
            &|| {
                checkpoints.set(checkpoints.get() + 1);
                if checkpoints.get() == 64 {
                    Err(crate::JournalError::NamespaceRouteMissing)
                } else {
                    Ok(())
                }
            },
            |_, _| {
                visits.set(visits.get() + 1);
                Ok(ControlFlow::Continue(()))
            },
        );
        assert!(matches!(
            refused,
            Err(crate::JournalError::NamespaceRouteMissing)
        ));
        assert_eq!(visits.get(), 0);
        assert_eq!(memory.retained_bytes(), 32);
        let served = with_row_checked::<Vec<bool>, _, std::convert::Infallible>(
            &bytes,
            &memory,
            &|| Ok(()),
            |_, _| Ok(ControlFlow::Continue(())),
        )
        .unwrap();
        assert!(matches!(served, ControlFlow::Continue(Ok(()))));
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_row_consumer_failure_precedes_a_later_checkpoint_failure() {
        use std::cell::Cell;

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let armed = Cell::new(false);
        let outcome = with_row_checked::<bool, _, _>(
            b"true",
            &memory,
            &|| {
                if armed.get() {
                    Err(crate::JournalError::NamespaceRouteMissing)
                } else {
                    Ok(())
                }
            },
            |_, _| {
                armed.set(true);
                Err::<ControlFlow<()>, _>("original consumer failure")
            },
        )
        .unwrap();
        assert!(matches!(
            outcome,
            ControlFlow::Continue(Err("original consumer failure"))
        ));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_row_consumer_uses_the_original_account_with_live_sibling() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut delivered = false;
        let outcome = with_row_checked::<bool, _, std::convert::Infallible>(
            b"true",
            &memory,
            &|| Ok(()),
            |context, _| {
                let _grant = context.reserve(1, 1).unwrap();
                assert!(memory.retained_bytes() > 32);
                delivered = true;
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap();
        assert!(matches!(outcome, ControlFlow::Continue(Ok(()))));
        assert!(delivered);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_model_workspace_refusal_is_never_stored_damage() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use std::error::Error;

        let neutral = source_failure::<ResourceBoundError>(SourceError::Scratch(
            precision_wire_model::ScratchRefusal,
        ));
        assert!(neutral.is_resource_refusal());
        assert!(
            neutral
                .source()
                .unwrap()
                .is::<precision_wire_model::ScratchRefusal>()
        );

        let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let refusal = validate_row_in::<bool>(b"true", &memory).unwrap_err();
        assert!(refusal.is_resource_refusal());
        assert!(matches!(
            refusal,
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 32,
                attempted,
            }) if attempted > 32
        ));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_malformed_claim_cannot_allocate_its_diagnostic_without_workspace() {
        use precision_claims::Claim;
        use std::error::Error;

        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let memory = ScopedMemory::new(&bounds);
        let mut outcome = None;
        let allocations = allocation_counter::measure(|| {
            outcome = Some(validate_row_in::<Claim>(b"!", &memory));
        });
        let failure = outcome.unwrap().unwrap_err();
        eprintln!(
            "malformed_claim_zero_workspace heap_peak_bytes={} retained_bytes={} failure={failure:?}",
            allocations.bytes_max,
            memory.retained_bytes()
        );
        let mut cause: &(dyn Error + 'static) = &failure;
        let lexical = loop {
            eprintln!("malformed_claim_cause={cause}");
            if let Some(lexical) = cause.downcast_ref::<justjson::Error>() {
                break lexical;
            }
            cause = cause
                .source()
                .expect("the original lexical cause remains walkable");
        };
        assert_eq!(lexical.offset(), 0);
        assert_eq!(lexical.kind(), &justjson::ErrorKind::Unexpected(b'!'));
        assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_large_reference_validates_without_materializing_its_byte_vector() {
        use precision_resource_bounds::ResourceBound;
        use precision_store::{Store, StoreRead, StoreWriter};
        use std::ops::ControlFlow;

        let bytes =
            precision_project_format::encode_record(&reference_with_bytes(vec![0x90; 65_536]))
                .unwrap();
        let fixture = super::super::editions::tests::item_fixture::item_fixture();
        let mut key = fixture.source.key().to_vec();
        key.push(super::super::RowKind::Reference.tag());
        key.extend_from_slice(&0_u64.to_be_bytes());
        let mut writer = fixture.store.write().unwrap();
        writer
            .put(fixture.tables.items().unwrap(), &key, &bytes)
            .unwrap();
        writer.commit().unwrap();
        let reader = fixture.store.read().unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(8192).build();
        assert!(bytes.len() as u64 > bounds.limit(ResourceBound::PassMemory));
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut allocations = None;
        reader
            .visit(fixture.tables.items().unwrap(), &key, &mut |_, value| {
                allocations = Some(allocation_counter::measure(|| {
                    assert_eq!(
                        validate_ordinal_in(super::super::RowKind::Reference, value, &memory)
                            .unwrap(),
                        ControlFlow::Continue(())
                    );
                }));
                ControlFlow::Continue(())
            })
            .unwrap();
        let allocations = allocations.unwrap();
        assert!(allocations.bytes_max <= 4096, "{allocations:?}");
        assert_eq!(memory.retained_bytes(), 32);
        let mut owned = None;
        let mut owned_allocations = None;
        reader
            .visit(fixture.tables.items().unwrap(), &key, &mut |_, value| {
                owned_allocations = Some(allocation_counter::measure(|| {
                    owned =
                        Some(
                            precision_project_format::decode_record::<
                                precision_claims::NativeReference,
                            >(value)
                            .unwrap(),
                        );
                }));
                ControlFlow::Continue(())
            })
            .unwrap();
        let owned_allocations = owned_allocations.unwrap();
        assert!(owned_allocations.bytes_max > bounds.limit(ResourceBound::PassMemory));
        assert!(owned.is_some());
        assert_eq!(memory.retained_bytes(), 32);
        eprintln!(
            "reference_source_bytes={} allocation_peak_bytes={}",
            bytes.len(),
            allocations.bytes_max,
        );
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    type RootFailure = precision_project_format::StoredRootError<
        precision_resource_bounds::ResourceBoundError,
        <precision_claims::NativeReference as precision_wire_model::SourceModel>::Error,
    >;

    #[test]
    fn a_large_reference_keeps_the_original_final_byte_domain_failure() {
        use precision_claims::NativeReferenceSourceError;
        use precision_project_format::StoredRootError;
        use precision_wire_model::{
            CollectionSourceError, ObjectModelError, ScalarSourceError, SequenceModelError,
        };
        use std::error::Error;

        let mut value = serde_json::to_value(reference_with_bytes(vec![0x90; 65_536])).unwrap();
        *value["bytes"].as_array_mut().unwrap().last_mut().unwrap() = serde_json::json!(256);
        let bytes = precision_project_format::encode_record(&value).unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let failure =
            validate_ordinal_in(super::super::RowKind::Reference, &bytes, &memory).unwrap_err();
        let DerivedError::StoredRow(stored) = &failure else {
            panic!("{failure:?}");
        };
        assert!(
            matches!(
                stored.downcast_ref::<RootFailure>(),
                Some(StoredRootError::Model {
                    source: ObjectModelError::Members(CollectionSourceError::Element {
                        index: 0,
                        source: NativeReferenceSourceError::Field5 { .. },
                    }),
                })
            ),
            "{failure:?}"
        );
        let mut cause: &(dyn Error + 'static) = &failure;
        let mut ordinal = None;
        loop {
            if let Some(SequenceModelError::Elements(CollectionSourceError::Element {
                index,
                ..
            })) = cause.downcast_ref::<SequenceModelError<ScalarSourceError>>()
            {
                ordinal = Some(*index);
            }
            if let Some(ScalarSourceError::Integer { target, source }) =
                cause.downcast_ref::<ScalarSourceError>()
            {
                assert_eq!(*target, "u8");
                assert_eq!(*source.kind(), std::num::IntErrorKind::PosOverflow);
                break;
            }
            cause = cause.source().unwrap_or_else(|| panic!("{failure:?}"));
        }
        assert_eq!(ordinal, Some(65_535));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stored_reference_bytes_preserve_scalar_and_legacy_refusals() {
        use super::super::RowKind;
        use precision_claims::NativeReference;

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let record =
            precision_project_format::encode_record(&reference_with_bytes(vec![0, 42])).unwrap();
        let template = String::from_utf8(record).unwrap();
        let expected_array = r#""bytes":[0,42]"#;
        assert!(template.contains(expected_array));
        for spelling in [
            r"[0,-0]",
            r"[0,256]",
            r"[0,1.0]",
            r"[0,01]",
            r#"[0,"42"]"#,
            r"[0,{}]",
            "null",
        ] {
            let candidate = template.replace(expected_array, &format!(r#""bytes":{spelling}"#));
            let ordinary =
                validate_row_in::<NativeReference>(candidate.as_bytes(), &memory).unwrap_err();
            let stored =
                validate_ordinal_in(RowKind::Reference, candidate.as_bytes(), &memory).unwrap_err();
            assert_eq!(format!("{stored:?}"), format!("{ordinary:?}"), "{spelling}");
        }
        for stage in ["file_image", "runtime_image"] {
            let mut row: serde_json::Value = serde_json::from_str(&template).unwrap();
            row["source"]["stage"] = serde_json::json!(stage);
            let record = precision_project_format::encode_record(&row).unwrap();
            assert!(
                validate_ordinal_in(RowKind::Reference, &record, &memory)
                    .unwrap()
                    .is_continue()
            );
            row["source"]["address"] = serde_json::json!("invalid address");
            let record = precision_project_format::encode_record(&row).unwrap();
            let ordinary = validate_row_in::<NativeReference>(&record, &memory).unwrap_err();
            let stored = validate_ordinal_in(RowKind::Reference, &record, &memory).unwrap_err();
            assert_eq!(format!("{stored:?}"), format!("{ordinary:?}"), "{stage}");
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn every_ordinal_kind_preserves_canonicality_and_the_callers_live_grants() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for (kind, mut bytes) in ordinal_rows() {
            assert_eq!(
                validate_ordinal_in(kind, &bytes, &memory).unwrap(),
                ControlFlow::Continue(())
            );
            assert_eq!(memory.retained_bytes(), 32, "{kind:?}");
            bytes.push(b' ');
            let failure = validate_ordinal_in(kind, &bytes, &memory).unwrap_err();
            assert!(
                matches!(failure, DerivedError::NonCanonical),
                "{kind:?}: {failure:?}"
            );
            assert_eq!(memory.retained_bytes(), 32, "{kind:?}");
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stored_address_refusals_preserve_original_address_errors_and_other_payloads() {
        use crate::derived::storage::RowKind;
        use precision_binary_model::VirtualAddress;
        use precision_claims::NativeQualificationRefusal;

        let address = VirtualAddress::new(u64::MAX);
        let variants = [
            NativeQualificationRefusal::UnprovenRoot { address },
            NativeQualificationRefusal::NotExecutable { address },
            NativeQualificationRefusal::PresentationOnly { address },
            NativeQualificationRefusal::Immediate {
                address,
                target: VirtualAddress::new(0),
            },
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for refusal in variants {
            let record = precision_project_format::encode_record(&refusal).unwrap();
            assert!(
                validate_ordinal_in(RowKind::Refusal, &record, &memory)
                    .unwrap()
                    .is_continue()
            );
            let canonical = String::from_utf8(record).unwrap();
            let invalid = canonical.replacen("18446744073709551615", "18446744073709551616", 1);
            let expected =
                validate_row_in::<NativeQualificationRefusal>(invalid.as_bytes(), &memory)
                    .unwrap_err();
            let actual =
                validate_ordinal_in(RowKind::Refusal, invalid.as_bytes(), &memory).unwrap_err();
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{invalid}");
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stored_read_evidence_keeps_all_query_variants_and_original_refusals() {
        use crate::derived::storage::RowKind;
        use precision_binary_model::InputIdentity;
        use precision_claims::{NativeReturnQuery, ReadObservation, ReadSelector};

        let input = InputIdentity::from_digest([0x81; 32]);
        let selectors = evidence_selectors(input);
        let observation = |selector| {
            precision_project_format::encode_record(
                &ReadObservation::builder()
                    .selector(selector)
                    .witness(input)
                    .build(),
            )
            .unwrap()
        };
        let return_query = |selector, suppressed| {
            precision_project_format::encode_record(
                &NativeReturnQuery::builder()
                    .selector(selector)
                    .suppressed(suppressed)
                    .build(),
            )
            .unwrap()
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for selector in selectors {
            assert_eq!(
                validate_read_observation_in(&observation(selector.clone()), &memory).unwrap(),
                ControlFlow::Continue(())
            );
            let record = return_query(selector, true);
            assert_eq!(
                validate_ordinal_in(RowKind::ReturnQuery, &record, &memory).unwrap(),
                ControlFlow::Continue(())
            );
            assert_eq!(memory.retained_bytes(), 32);
        }

        let canonical = String::from_utf8(observation(ReadSelector::Policy)).unwrap();
        for changed in [
            canonical.replace(r#""policy""#, r#""\u0070olicy""#),
            canonical.replace(r#""policy""#, r#""unknown""#),
            canonical.replace(r#""query":"policy""#, r#""query":"policy","extra":true"#),
            canonical.replace(&input.to_string(), "invalid digest"),
        ] {
            assert_ne!(changed, canonical);
            let expected =
                validate_row_in::<ReadObservation>(changed.as_bytes(), &memory).unwrap_err();
            let original = validate_read_observation_in(changed.as_bytes(), &memory).unwrap_err();
            assert_eq!(
                format!("{original:?}"),
                format!("{expected:?}"),
                "{changed}"
            );
            assert_eq!(memory.retained_bytes(), 32);
        }
        let canonical = String::from_utf8(return_query(ReadSelector::Policy, false)).unwrap();
        for changed in [
            canonical.replace(r#""policy""#, r#""\u0070olicy""#),
            canonical.replace(r#""policy""#, r#""unknown""#),
            canonical.replace(r#""suppressed":false"#, r#""suppressed":"false""#),
        ] {
            assert_ne!(changed, canonical);
            let expected =
                validate_row_in::<NativeReturnQuery>(changed.as_bytes(), &memory).unwrap_err();
            let original =
                validate_ordinal_in(RowKind::ReturnQuery, changed.as_bytes(), &memory).unwrap_err();
            assert_eq!(
                format!("{original:?}"),
                format!("{expected:?}"),
                "{changed}"
            );
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn evidence_selectors(
        input: precision_binary_model::InputIdentity,
    ) -> [precision_claims::ReadSelector; 6] {
        use precision_binary_model::{ImageStage, StageAddress, VirtualAddress};
        use precision_claims::{Element, FactKey, FactKind, NamespaceId, ReadSelector};
        let address = VirtualAddress::new(u64::MAX);
        let kind = FactKind::Name;
        let fact = FactKey::builder()
            .element(Element::new(input, StageAddress::RuntimeImage(address)))
            .kind(kind)
            .build();
        [
            ReadSelector::Policy,
            ReadSelector::Selection,
            ReadSelector::Upstream {
                namespace: NamespaceId::new(input),
            },
            ReadSelector::Enumeration {
                input: Some(input),
                stage: Some(ImageStage::RuntimeImage),
                kind,
            },
            ReadSelector::Unmapped {
                input,
                address,
                mapping: input,
                kind,
            },
            ReadSelector::Fact { fact },
        ]
    }

    #[test]
    fn escaped_ordinal_lexemes_preserve_resource_and_canonicality_causes() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for (kind, mut bytes) in ordinal_rows() {
            let character = bytes.iter().position(|byte| *byte == b'"').unwrap() + 1;
            assert!(bytes[character].is_ascii_alphanumeric());
            let escaped = format!("\\u{:04x}", bytes[character]);
            bytes.splice(character..=character, escaped.bytes());
            let roomy = ResourceBounds::default();
            assert!(
                matches!(
                    validate_ordinal_in(kind, &bytes, &ScopedMemory::new(&roomy)),
                    Err(DerivedError::NonCanonical)
                ),
                "{kind:?}"
            );
            let failure =
                validate_ordinal_in(kind, &bytes, &memory).expect_err(&format!("{kind:?}"));
            assert!(
                matches!(failure, DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 32,
                attempted,
            }) if attempted > 32),
                "{kind:?}: {failure:?}"
            );
            assert_eq!(memory.retained_bytes(), 32, "{kind:?}");
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn consumer_failure_preserves_its_type_and_the_callers_live_workspace() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let reserved = memory.reserve(32).unwrap();
        let mut calls = 0;
        let outcome = with_row::<u64, std::io::ErrorKind>(b"1", &memory, |_, value| {
            calls += 1;
            assert!(memory.retained_bytes() >= 32);
            let projected = precision_wire_model::project(value, &mut |node| {
                assert!(matches!(node, precision_wire_model::WireNode::Unsigned(1)));
                std::ops::ControlFlow::Continue(())
            })
            .unwrap();
            assert_eq!(projected, precision_wire_model::Projection::Completed);
            Err(std::io::ErrorKind::BrokenPipe)
        });
        assert!(matches!(
            outcome,
            Ok(ControlFlow::Continue(Err(std::io::ErrorKind::BrokenPipe)))
        ));
        assert_eq!(calls, 1);
        assert_eq!(memory.retained_bytes(), 32);
        drop(reserved);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn consumer_failure_stops_model_work_and_precedes_repeated_delivery() {
        use precision_wire_model::{ModelVisitor, Projection, SourceModel, SourceNode};
        use std::cell::Cell;

        thread_local! { static COMPLETED_MODEL_WORK: Cell<usize> = const { Cell::new(0) }; }
        struct RepeatingModel;
        impl SourceModel for RepeatingModel {
            type Error = std::io::Error;
            fn visit_source_failure_diagnostics(
                _: &mut Self::Error,
                _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
            ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
            {
                Ok(ControlFlow::Continue(()))
            }
            fn with_source(
                _: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
                source: SourceNode<'_>,
                visitor: &mut ModelVisitor<'_>,
            ) -> Result<Projection, Self::Error> {
                assert!(matches!(source, SourceNode::Number("1")));
                let first = visitor(&1_u64);
                if first.is_continue() {
                    COMPLETED_MODEL_WORK.with(|count| count.set(count.get() + 1));
                } else {
                    let _ = visitor(&1_u64);
                }
                Ok(Projection::Completed)
            }
        }
        COMPLETED_MODEL_WORK.with(|count| count.set(0));
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut calls = 0;
        let outcome = with_row::<RepeatingModel, std::io::ErrorKind>(b"1", &memory, |_, _| {
            calls += 1;
            Err(std::io::ErrorKind::BrokenPipe)
        });
        assert!(matches!(
            outcome,
            Ok(ControlFlow::Continue(Err(std::io::ErrorKind::BrokenPipe)))
        ));
        assert_eq!(calls, 1);
        COMPLETED_MODEL_WORK.with(|count| assert_eq!(count.get(), 1));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn noncanonical_source_never_reaches_the_consumer() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut calls = 0;
        let outcome = with_row::<u64, std::convert::Infallible>(b"1 ", &memory, |_, _| {
            calls += 1;
            Ok(ControlFlow::Continue(()))
        });
        assert!(matches!(outcome, Err(DerivedError::NonCanonical)));
        assert_eq!(calls, 0);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    #[expect(
        clippy::result_large_err,
        reason = "the size of the error is what the reservation must admit"
    )]
    fn canonical_validation_precedes_the_replay_result_reservation() {
        type LargeVisitorError = [u8; 32 * 1024];

        let limit = 16 * 1024;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();

        let spelling = with_row::<bool, LargeVisitorError>(b"true ", &memory, |_, _| {
            panic!("noncanonical source reached its consumer")
        });
        assert!(matches!(spelling, Err(DerivedError::NonCanonical)));
        let admitted = with_row::<bool, LargeVisitorError>(b"true", &memory, |_, _| {
            panic!("consumer delivery followed a refused result reservation")
        });
        assert!(matches!(
            admitted,
            Err(DerivedError::Bound(precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassMemory,
                limit: actual,
                attempted,
            })) if actual == limit && attempted > limit
        ));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
