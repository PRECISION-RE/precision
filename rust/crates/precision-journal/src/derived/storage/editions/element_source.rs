use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_claims::Element;
use precision_project_format::{
    EmissionMode, ModelSourceError, SourceDocument, SourceError, StoredRootError,
    validate_stored_root,
};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_wire_model::{Projection, SourceModel};

use crate::DerivedError;
use crate::derived::error::StoredRowCausePreparation;
use crate::derived::storage::stored_row::{
    prepare_model_cause, replay_source_failure, source_failure, source_inspection_failure,
    traverse_stored_model,
};

mod callback;

type ElementProjectionState<'call, 'source, 'workspace, 'resources, A> = (
    &'call SourceDocument<'source, 'workspace, 'resources, A>,
    &'call ScopedMemory<'resources, A>,
    &'call mut Option<Element>,
    MemoryReservation<'call, 'resources, A>,
);

type StoredElementError<A> =
    StoredRootError<<A as ResourceAdmission>::Error, <Element as SourceModel>::Error>;

/// A fixed element retaining only its actual completed-result admission.
#[derive(Debug)]
pub(super) struct ReservedElement<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) element: Element,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

fn transient_bytes<A: ResourceAdmission + ?Sized>()
-> Result<u64, precision_wire_model::ProjectionError> {
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<SourceDocument<'_, '_, '_, A>>(),
            size_of::<Element>(),
            size_of::<Option<callback::ElementOutcome>>(),
            size_of::<Option<Element>>(),
            size_of::<Option<precision_wire_model::ProjectionError>>(),
            size_of::<precision_wire_model::TypedFailureCapture>(),
            size_of::<ElementProjectionState<'_, '_, '_, '_, A>>(),
            size_of::<ElementProjectionState<'_, '_, '_, '_, A>>(),
            size_of::<
                for<'capture> fn(
                    &'capture precision_wire_model::TypedFailureCapture,
                    ElementProjectionState<'_, '_, '_, '_, A>,
                ) -> Result<Projection, DerivedError>,
            >(),
            size_of::<Result<u64, precision_wire_model::ProjectionError>>(),
            size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>(),
            size_of::<
                Result<Projection, precision_wire_model::TypedFailureBoundaryError<DerivedError>>,
            >(),
            size_of::<Result<Projection, SourceError<A::Error, Infallible>>>(),
            size_of::<Option<StoredRowCausePreparation<StoredElementError<A>>>>(),
            size_of::<
                Result<
                    ControlFlow<(), StoredRowCausePreparation<StoredElementError<A>>>,
                    DerivedError,
                >,
            >(),
            size_of::<Result<ControlFlow<()>, StoredElementError<A>>>(),
            size_of::<Result<ControlFlow<()>, DerivedError>>(),
            size_of::<
                Result<
                    ControlFlow<()>,
                    precision_wire_model::TypedFailureBoundaryError<DerivedError>,
                >,
            >(),
        ],
    )
}

/// Consumes the actual typed element entrance under the original source account.
///
/// # Errors
/// Original lexical, model, canonicality or cumulative admission refusal.
pub(super) fn read_element<'memory, 'resources, A>(
    bytes: &[u8],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), ReservedElement<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = memory.reserve(size_of::<ReservedElement<'_, '_, A>>() as u64);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = reservation.map_err(Into::into)?;
    let transient = memory.reserve(transient_bytes::<A>().map_err(DerivedError::from)?);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let transient = transient.map_err(Into::into)?;
    let validated = precision_wire_model::with_typed_failure_state(
        (bytes, memory),
        validate_element_source::<A>,
    )
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            DerivedError::UnreportedSourceInspection
        }
    });
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if validated?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let document = SourceDocument::parse(bytes, memory);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let document = document.map_err(replay_source_failure)?;
    let mut element = None;
    let preparation_bytes =
        super::callback_preparation::bootstrap_bytes::<A>().map_err(DerivedError::from)?;
    let preparation = memory.reserve(preparation_bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let preparation = preparation.map_err(Into::into)?;
    let outcome = precision_wire_model::with_typed_failure_state(
        (&document, memory, &mut element, preparation),
        project_element_scoped::<A>,
    )
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            DerivedError::UnreportedWitnessStop
        }
    })?;
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    let element = element.ok_or_else(|| {
        source_inspection_failure(
            precision_wire_model::SourceFailureClass::Unknown,
            ElementProjectionError::MissingRoot,
        )
    })?;
    let prepared = ReservedElement {
        element,
        _reservation: reservation,
    };
    drop(transient);
    Ok(ControlFlow::Continue(prepared))
}

fn validate_element_source<A>(
    capture: &precision_wire_model::TypedFailureCapture,
    (bytes, memory): (&[u8], &ScopedMemory<'_, A>),
) -> Result<ControlFlow<()>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue(cause) = prepare_model_cause::<StoredElementError<A>, A>(
        memory,
        capture,
        traverse_stored_model::<Element, A, Infallible>,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let outcome = validate_stored_root::<Element, A>(bytes, EmissionMode::Record, memory);
    match outcome {
        Ok(flow) => {
            drop(cause);
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            Ok(flow)
        }
        Err(source) => match capture.capture() {
            Ok(true) => Err(match source {
                StoredRootError::Source { source } => source_failure(source),
                StoredRootError::ReplaySource { source } => replay_source_failure(source),
                StoredRootError::NotCanonical => DerivedError::NonCanonical,
                StoredRootError::Model { source } => {
                    let classification = Element::classify_source_failure(&source);
                    DerivedError::InitialStoredModelInspection {
                        classification,
                        source: cause.retain(StoredRootError::Model { source }),
                    }
                }
                source => DerivedError::RetainedSourceInspection {
                    classification: precision_wire_model::SourceFailureClass::Operational,
                    source: cause.retain(source),
                },
            }),
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(source) => Err(source.into()),
        },
    }
}

fn project_element_scoped<A>(
    capture: &precision_wire_model::TypedFailureCapture,
    (document, memory, element, preparation): ElementProjectionState<'_, '_, '_, '_, A>,
) -> Result<Projection, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let ControlFlow::Continue(cause) = prepare_model_cause::<StoredElementError<A>, A>(
        memory,
        capture,
        traverse_stored_model::<Element, A, Infallible>,
    )?
    else {
        return Ok(Projection::Stopped);
    };
    let mut cause = Some(cause);
    let support_bytes = match super::callback_preparation::support_bytes::<A>() {
        Ok(bytes) => bytes,
        Err(source) => return select_element_failure(capture, DerivedError::from(source)),
    };
    let support = match reserve_element_phase(capture, memory, support_bytes)? {
        ControlFlow::Continue(grant) => grant,
        ControlFlow::Break(verdict) => return Ok(verdict),
    };
    drop(preparation);
    match precision_wire_model::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select_element_failure(capture, DerivedError::from(source)),
    }
    let (construction_bytes, resident_bytes) =
        match callback::workspace_bytes::<A, _, _, _>(callback::construct) {
            Ok(bytes) => bytes,
            Err(source) => return select_element_failure(capture, DerivedError::from(source)),
        };
    let construction = match reserve_element_phase(capture, memory, construction_bytes)? {
        ControlFlow::Continue(grant) => grant,
        ControlFlow::Break(verdict) => return Ok(verdict),
    };
    let resident = match reserve_element_phase(capture, memory, resident_bytes)? {
        ControlFlow::Continue(grant) => grant,
        ControlFlow::Break(verdict) => return Ok(verdict),
    };
    drop(support);
    match precision_wire_model::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select_element_failure(capture, DerivedError::from(source)),
    }
    let mut projected = None;
    let mut protocol = None;
    let constructor: fn(_) -> _ = callback::construct;
    let mut consume = constructor((&mut projected, &mut protocol, capture));
    drop(construction);
    match precision_wire_model::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select_element_failure(capture, DerivedError::from(source)),
    }
    let outcome = document.project(&mut consume);
    drop(consume);
    let outcome = match (protocol, projected) {
        (Some(source), _) => Err(DerivedError::from(source)),
        (None, Some(Err(source))) => {
            let destination = cause
                .take()
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            Err(model_failure::<A>(source, destination))
        }
        (None, Some(Ok(ControlFlow::Continue(value))))
            if matches!(outcome, Ok(Projection::Completed)) =>
        {
            *element = Some(value);
            Ok(Projection::Completed)
        }
        (None, _) => select_unprojected(capture, outcome),
    };
    drop(cause);
    drop(resident);
    let checkpoint = precision_wire_model::projection_checkpoint().map_err(DerivedError::from);
    match outcome {
        Err(source) => Err(source),
        Ok(projected) => match checkpoint? {
            ControlFlow::Continue(()) => Ok(projected),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        },
    }
}

fn reserve_element_phase<'memory, 'resources, A>(
    capture: &precision_wire_model::TypedFailureCapture,
    memory: &'memory ScopedMemory<'resources, A>,
    bytes: u64,
) -> Result<ControlFlow<Projection, MemoryReservation<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let grant = memory.reserve(bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(Projection::Stopped));
    }
    match grant {
        Ok(grant) => Ok(ControlFlow::Continue(grant)),
        Err(source) => select_element_failure(capture, source.into()).map(ControlFlow::Break),
    }
}

/// Outcome of a document that ended without delivering an element.
fn select_unprojected<Admission>(
    capture: &precision_wire_model::TypedFailureCapture,
    outcome: Result<Projection, SourceError<Admission, Infallible>>,
) -> Result<Projection, DerivedError>
where
    Admission: std::error::Error + Send + Sync + Into<DerivedError> + 'static,
{
    match outcome {
        Ok(Projection::Completed) => select_element_failure(
            capture,
            source_inspection_failure(
                precision_wire_model::SourceFailureClass::Unknown,
                ElementProjectionError::MissingRoot,
            ),
        ),
        Ok(Projection::Stopped) => Ok(Projection::Stopped),
        Err(source) => match capture.capture() {
            Ok(true) => Err(replay_source_failure(source)),
            Ok(false) => Ok(Projection::Stopped),
            Err(prior) => Err(DerivedError::from(prior)),
        },
    }
}

fn select_element_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    source: DerivedError,
) -> Result<Projection, DerivedError> {
    match capture.capture() {
        Ok(true) => Err(source),
        Ok(false) => Ok(Projection::Stopped),
        Err(prior) => Err(DerivedError::from(prior)),
    }
}

fn model_failure<A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized>(
    source: precision_wire_model::ModelProjectionError<<Element as SourceModel>::Error>,
    cause: StoredRowCausePreparation<StoredElementError<A>>,
) -> DerivedError {
    match ModelSourceError::<A::Error, _, Infallible>::from(source) {
        ModelSourceError::Source { source } => replay_source_failure(source),
        ModelSourceError::Domain { source } => {
            let classification = Element::classify_source_failure(&source);
            DerivedError::RetainedSourceInspection {
                classification,
                source: cause.retain(StoredRootError::Model { source }),
            }
        }
        ModelSourceError::Visitor { source } => match source {},
    }
}

#[derive(Debug, thiserror::Error)]
enum ElementProjectionError {
    #[error("typed element source delivered no root")]
    MissingRoot,
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
    use precision_project_format::{encode_identity, encode_record};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use precision_types::TypeId;

    use super::*;
    use crate::derived::tests::support::{RecordingAdmission, RecordingBounds};

    #[test]
    fn every_fixed_element_form_preserves_identity_with_bounded_source_workspace() {
        let input = InputIdentity::of_content(b"element input");
        for element in [
            Element::new(input, StageAddress::FileImage(FileOffset::new(u64::MAX))),
            Element::new(
                input,
                StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
            ),
            Element::Type {
                type_id: TypeId::from_digest([7; 32]),
            },
        ] {
            let bytes = encode_identity(&element).unwrap();
            assert_eq!(bytes, encode_record(&element).unwrap());
            let admission = RecordingAdmission {
                bounds: ResourceBounds::default(),
                peak: Cell::new(0),
            };
            let memory = ScopedMemory::new(&admission);
            let sibling = memory.reserve(32).unwrap();
            let mut prepared = None;
            let allocations = allocation_counter::measure(|| {
                let ControlFlow::Continue(element) = read_element(&bytes, &memory).unwrap() else {
                    panic!("valid element stopped");
                };
                prepared = Some(element);
            });
            let prepared = prepared.unwrap();
            drop(bytes);
            assert_eq!(prepared.element, element);
            assert!(
                allocations.bytes_max <= admission.peak.get() - 32,
                "{allocations:?}"
            );
            assert_eq!(memory.retained_bytes(), 32 + size_of_val(&prepared) as u64);
            eprintln!(
                "fixed_element_workspace_peak_bytes={} result_bytes={} heap_peak_bytes={}",
                admission.peak.get(),
                size_of_val(&prepared),
                allocations.bytes_max
            );
            drop(prepared);
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn fixed_element_siblings_coexist_with_the_next_complete_source_workspace() {
        let element = Element::Type {
            type_id: TypeId::from_digest([3; 32]),
        };
        let bytes = encode_identity(&element).unwrap();
        let admission = RecordingBounds::default();
        let memory = ScopedMemory::new(&admission);
        let ControlFlow::Continue(first) = read_element(&bytes, &memory).unwrap() else {
            panic!("valid element stopped");
        };
        let retained = memory.retained_bytes();
        let peak = admission.peak.get();
        assert_eq!(retained, size_of_val(&first) as u64);
        drop(first);
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(peak + retained - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(first) = read_element(&bytes, &memory).unwrap() else {
            panic!("valid element stopped");
        };
        assert!(matches!(
            read_element(&bytes, &memory),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit, attempted,
            })) if limit == peak + retained - 1 && attempted == peak + retained
        ));
        assert_eq!(memory.retained_bytes(), retained);
        assert_eq!(first.element, element);
        drop(first);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn fixed_result_admission_precedes_malformed_source() {
        let result_bytes = size_of::<ReservedElement<'_, '_, ResourceBounds>>() as u64;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(result_bytes - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        assert!(matches!(
            read_element(b"{", &memory),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit, attempted,
            })) if limit == result_bytes - 1 && attempted == result_bytes
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }
}
