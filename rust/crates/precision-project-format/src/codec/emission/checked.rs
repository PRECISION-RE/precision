use std::error::Error;
use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    SourceContext, TypedFailureBoundaryError, TypedFailureCapture, WireValue,
};

use super::emitter::Emitter;
use super::{EmissionMode, EmissionSink};
use crate::codec::{CheckedEmissionError, EmissionError};

enum EmissionCheckpointFault<Checkpoint> {
    Projection(precision_wire_model::ProjectionError),
    Checkpoint(Checkpoint),
}

/// One checked representation using the driver's original account and cancellation.
pub(in crate::codec) trait CheckedEmissionRepresentation {
    fn emit_with_context(
        &self,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        cancellation: &mut dyn FnMut() -> ControlFlow<()>,
        context: SourceContext<'_>,
    ) -> Result<(), EmissionError>;
}

impl<V: WireValue + ?Sized> CheckedEmissionRepresentation for V {
    fn emit_with_context(
        &self,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        cancellation: &mut dyn FnMut() -> ControlFlow<()>,
        context: SourceContext<'_>,
    ) -> Result<(), EmissionError> {
        super::entry::emit_scoped_until_with_context(self, mode, sink, cancellation, Some(context))
    }
}

/// Emits canonical bytes under one caller-owned admission and checkpoint.
///
/// # Errors
/// Original admission, checkpoint, projection, emission or sink refusal.
pub fn emit_scoped_checked<V, A, C, F>(
    value: &V,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut F,
) -> Result<ControlFlow<()>, CheckedEmissionError<A::Error, C>>
where
    V: WireValue + ?Sized,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    F: FnMut() -> Result<(), C>,
{
    emit_scoped_checked_with_context(value, mode, sink, memory, checkpoint, None)
}

pub(crate) fn emit_scoped_checked_with_context<V, A, C, F>(
    value: &V,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut F,
    context: Option<precision_wire_model::SourceContext<'_>>,
) -> Result<ControlFlow<()>, CheckedEmissionError<A::Error, C>>
where
    V: WireValue + ?Sized,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    F: FnMut() -> Result<(), C>,
{
    emit_scoped_checked_in_reply(value, mode, sink, memory, checkpoint, context, 0)
}

/// The caller may lend its vacant reply on the same memory account until emission completes.
/// The final checked result has a separate receiving slot.
#[expect(
    clippy::mut_mut,
    reason = "the charge sizes the reborrows the frames hold"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
pub(in crate::codec) fn emit_scoped_checked_in_reply<V, A, C, F>(
    value: &V,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut F,
    context: Option<precision_wire_model::SourceContext<'_>>,
    vacant_reply: usize,
) -> Result<ControlFlow<()>, CheckedEmissionError<A::Error, C>>
where
    V: CheckedEmissionRepresentation + ?Sized,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    F: FnMut() -> Result<(), C>,
{
    type Cause<A, C> = CheckedEmissionError<A, C>;
    type Delivery<A, C> = Result<(Result<(), EmissionError>, ControlFlow<()>), Cause<A, C>>;
    type CheckpointFault<C> = Option<EmissionCheckpointFault<C>>;
    if precision_wire_model::projection_checkpoint()
        .map_err(CheckedEmissionError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let initial = checkpoint();
    if precision_wire_model::projection_checkpoint()
        .map_err(CheckedEmissionError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    initial.map_err(CheckedEmissionError::Checkpoint)?;
    let owning = if context.is_none() {
        size_of::<std::cell::RefCell<Option<super::account_failure::AccountFailure<A::Error>>>>()
    } else {
        0
    };
    let driving = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<precision_wire_model::SourceContext<'_>>(),
            size_of::<(
                &&V,
                &EmissionMode,
                &mut &mut dyn EmissionSink,
                &&ScopedMemory<'_, A>,
                &mut &mut F,
                &&TypedFailureCapture,
            )>(),
            owning,
        ],
    )
    .map_err(CheckedEmissionError::Projection)?;
    let projection = size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let capture = size_of::<Result<bool, precision_wire_model::ProjectionError>>();
    let polling = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Option<()>>(),
            size_of::<Result<(), C>>(),
            projection.max(capture),
        ],
    )
    .map_err(CheckedEmissionError::Projection)?
    .max(size_of::<CheckpointFault<C>>() as u64);
    let projection_reply = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<CheckpointFault<C>>(),
            size_of::<
                Result<
                    precision_wire_model::Projection,
                    precision_wire_model::ProjectionVisitError<EmissionError>,
                >,
            >(),
        ],
    )
    .map_err(CheckedEmissionError::Projection)?;
    let emitting =
        precision_wire_model::checked_workspace_size(driving, &[size_of::<Emitter<'_, '_>>()])
            .and_then(|bytes| {
                bytes
                    .checked_add(polling.max(projection_reply))
                    .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)
            })
            .map_err(CheckedEmissionError::Projection)?;
    // The emitter has retired before the final checkpoint or error transfer.
    let completing = precision_wire_model::checked_workspace_size(
        driving,
        &[size_of::<(Result<(), EmissionError>, ControlFlow<()>)>()
            + size_of::<CheckpointFault<C>>()],
    )
    .map_err(CheckedEmissionError::Projection)?
    .max(
        driving
            .checked_add(polling)
            .ok_or(CheckedEmissionError::Projection(
                precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
            ))?,
    );
    let callback_admission = size_of::<Result<u64, A::Error>>()
        .max(size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>());
    let preparing = precision_wire_model::checked_workspace_size(
        driving,
        &[callback_admission, projection, size_of::<u64>()],
    )
    .map_err(CheckedEmissionError::Projection)?;
    let selecting = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<CheckpointFault<C>>(),
            size_of::<Delivery<A::Error, C>>(),
            owning,
        ],
    )
    .map_err(CheckedEmissionError::Projection)?;
    // The delivery retires the emitter and its pending callback before the
    // owning scope chooses the concrete cause and transfers its typed reply.
    let returning =
        size_of::<Result<ControlFlow<()>, TypedFailureBoundaryError<Cause<A::Error, C>>>>() as u64;
    let during_emission = preparing
        .max(emitting)
        .max(completing)
        .saturating_sub(vacant_reply as u64);
    let mut frame = 0_u64;
    for bytes in [
        size_of::<TypedFailureCapture>() as u64,
        size_of::<MemoryReservation<'_, '_, A>>() as u64,
        during_emission.max(selecting).max(returning),
    ] {
        let total = memory.checked_bytes(frame, bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(CheckedEmissionError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        frame = total.map_err(CheckedEmissionError::Admission)?;
    }
    let reservation = memory.reserve(frame);
    if precision_wire_model::projection_checkpoint()
        .map_err(CheckedEmissionError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _reservation = reservation.map_err(CheckedEmissionError::Admission)?;
    match precision_wire_model::with_typed_failure_scope(|capture| {
        let mut deliver =
            |context: precision_wire_model::SourceContext<'_>| -> Delivery<A::Error, C> {
                let cancellation_bytes =
                    size_of::<(&mut &mut F, &mut CheckpointFault<C>, &&TypedFailureCapture)>();
                let callback_bytes = memory.checked_bytes(
                    cancellation_bytes as u64,
                    size_of::<MemoryReservation<'_, '_, A>>() as u64,
                );
                if precision_wire_model::projection_checkpoint()
                    .map_err(CheckedEmissionError::Projection)?
                    .is_break()
                {
                    return Ok((Ok(()), ControlFlow::Break(())));
                }
                let callback_bytes = callback_bytes.map_err(CheckedEmissionError::Admission)?;
                let callback = memory.reserve(callback_bytes);
                if precision_wire_model::projection_checkpoint()
                    .map_err(CheckedEmissionError::Projection)?
                    .is_break()
                {
                    return Ok((Ok(()), ControlFlow::Break(())));
                }
                let _callback = callback.map_err(CheckedEmissionError::Admission)?;
                let mut failure = None;
                let mut cancellation = || {
                    if failure.is_some() {
                        return ControlFlow::Break(());
                    }
                    match precision_wire_model::projection_checkpoint() {
                        Ok(ControlFlow::Continue(())) => {}
                        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                        Err(source) => {
                            failure = Some(EmissionCheckpointFault::Projection(source));
                            return ControlFlow::Break(());
                        }
                    }
                    let checked = checkpoint();
                    match precision_wire_model::projection_checkpoint() {
                        Ok(ControlFlow::Continue(())) => {}
                        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                        Err(source) => {
                            drop(checked);
                            failure = Some(EmissionCheckpointFault::Projection(source));
                            return ControlFlow::Break(());
                        }
                    }
                    match checked {
                        Ok(()) => ControlFlow::Continue(()),
                        Err(cause) => {
                            match capture.capture() {
                                Ok(true) => {
                                    failure = Some(EmissionCheckpointFault::Checkpoint(cause));
                                }
                                Ok(false) => {}
                                Err(source) => {
                                    drop(cause);
                                    failure = Some(EmissionCheckpointFault::Projection(source));
                                }
                            }
                            ControlFlow::Break(())
                        }
                    }
                };
                debug_assert!(size_of_val(&cancellation) <= cancellation_bytes);
                let delivery = match value.emit_with_context(mode, sink, &mut cancellation, context)
                {
                    Ok(()) => {
                        let completed = cancellation();
                        (Ok(()), completed)
                    }
                    Err(source) => (Err(source), ControlFlow::Continue(())),
                };
                drop(cancellation);
                match failure {
                    Some(EmissionCheckpointFault::Projection(source)) => {
                        Err(CheckedEmissionError::Projection(source))
                    }
                    Some(EmissionCheckpointFault::Checkpoint(source)) => {
                        Err(CheckedEmissionError::Checkpoint(source))
                    }
                    None => Ok(delivery),
                }
            };
        let (emitted, completion) = if let Some(context) = context {
            let outcome = deliver(context);
            drop(deliver);
            outcome?
        } else {
            let account_failure = std::cell::RefCell::new(None);
            let ControlFlow::Continue(account) =
                super::canonical_account::CanonicalAccount::new(memory, &account_failure, capture)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let outcome = deliver(precision_wire_model::SourceContext::charged(&account));
            drop(deliver);
            drop(account);
            let outcome = outcome?;
            if let Some(cause) = account_failure.into_inner() {
                return Err(match cause {
                    super::account_failure::AccountFailure::Admission(source)
                    | super::account_failure::AccountFailure::Diagnostic(
                        crate::codec::DiagnosticPreparationError::Admission(source),
                    ) => CheckedEmissionError::Admission(source),
                    super::account_failure::AccountFailure::Diagnostic(source) => {
                        CheckedEmissionError::DiagnosticPreparation(source)
                    }
                    super::account_failure::AccountFailure::Scratch(source) => {
                        CheckedEmissionError::ScratchPreparation(source)
                    }
                });
            }
            outcome
        };
        if completion.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match emitted {
            Ok(()) => Ok(ControlFlow::Continue(())),
            Err(EmissionError::Stopped) => match precision_wire_model::projection_checkpoint() {
                Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                Ok(ControlFlow::Continue(())) => {
                    Err(CheckedEmissionError::Emission(EmissionError::Stopped))
                }
                Err(source) => Err(CheckedEmissionError::Projection(source)),
            },
            Err(source) => Err(CheckedEmissionError::Emission(source)),
        }
    }) {
        Ok(flow) => Ok(flow),
        Err(TypedFailureBoundaryError::Operation(source)) => Err(source),
        Err(TypedFailureBoundaryError::Unreported) => {
            Err(CheckedEmissionError::UnreportedTypedStop)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ops::ControlFlow;

    use precision_resource_bounds::{
        ResourceAdmission, ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };
    use precision_wire_model::{
        MemberVisitor, RepresentedMemberVisitor, WireNode, WireObject, WireText, WireValue,
    };

    use super::{CheckedEmissionError, EmissionMode, emit_scoped_checked};
    use crate::codec::emission::ByteSink;

    struct NestedRefusal {
        bounds: ResourceBounds,
        entered: Cell<bool>,
        refuse: bool,
    }

    impl ResourceAdmission for NestedRefusal {
        type Error = ResourceBoundError;

        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
        fn prepare_diagnostic_retention(
            &self,
            reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
            resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, registration)
        }

        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
            cause
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            if self.refuse && self.entered.get() && bound == ResourceBound::PassMemory {
                return Err(ResourceBoundError::LimitReached {
                    bound,
                    limit: current,
                    attempted: current + additional,
                });
            }
            self.bounds.checked_total(bound, current, additional)
        }
    }

    #[derive(Debug)]
    struct Object<'a> {
        entered: &'a Cell<bool>,
        child: &'a Cell<usize>,
    }

    impl WireValue for Object<'_> {
        fn visit_root(
            &self,
            visitor: &mut precision_wire_model::NodeVisitor<'_>,
        ) -> ControlFlow<()> {
            self.entered.set(true);
            visitor(WireNode::Object(self))
        }
    }

    impl WireObject for Object<'_> {
        fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
            panic!("eager traversal")
        }

        fn visit_represented_members(
            &self,
            visitor: &mut RepresentedMemberVisitor<'_>,
        ) -> ControlFlow<()> {
            self.child.set(self.child.get() + 1);
            visitor(WireText::Utf8("value"), &true)
        }
    }

    #[test]
    fn nested_canonical_traversal_uses_the_original_account() {
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            for refuse in [true, false] {
                let admission = NestedRefusal {
                    bounds: ResourceBounds::default(),
                    entered: Cell::new(false),
                    refuse,
                };
                let memory = ScopedMemory::new(&admission);
                let sibling = memory.reserve(1).unwrap();
                let child = Cell::new(0);
                let object = Object {
                    entered: &admission.entered,
                    child: &child,
                };
                let mut sink = ByteSink::default();
                let outcome = emit_scoped_checked(&object, mode, &mut sink, &memory, &mut || {
                    Ok::<_, std::io::Error>(())
                });
                if refuse {
                    assert!(matches!(
                        outcome,
                        Err(CheckedEmissionError::Admission(
                            ResourceBoundError::LimitReached {
                                bound: ResourceBound::PassMemory,
                                ..
                            }
                        ))
                    ));
                    assert_eq!(sink.into_bytes(), [] as [u8; 0]);
                    assert_eq!(child.get(), 0);
                } else {
                    assert!(matches!(outcome, Ok(ControlFlow::Continue(()))));
                    assert_eq!(sink.into_bytes(), br#"{"value":true}"#);
                    assert!(child.get() > 0);
                }
                assert_eq!(memory.retained_bytes(), 1);
                drop(sibling);
                assert_eq!(memory.retained_bytes(), 0);
            }
        }
    }

    #[test]
    fn canonical_emission_completes_sibling_release_inside_original_admission() {
        use crate::codec::scratch_reservation_test_support::SourceReentryAdmission;

        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            let admission = SourceReentryAdmission::new();
            let memory = ScopedMemory::new(&admission);
            let mut sibling = memory.reserve(1).unwrap();
            admission.set_sibling(sibling.detach().unwrap());
            drop(sibling);
            let entered = Cell::new(false);
            let child = Cell::new(0);
            let object = Object {
                entered: &entered,
                child: &child,
            };
            let mut sink = ByteSink::default();
            admission.arm();
            let outcome = emit_scoped_checked(&object, mode, &mut sink, &memory, &mut || {
                Ok::<_, std::io::Error>(())
            });
            assert!(matches!(outcome, Ok(ControlFlow::Continue(()))));
            assert!(admission.released());
            assert!(entered.get());
            assert!(child.get() > 0);
            assert_eq!(sink.into_bytes(), br#"{"value":true}"#);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
