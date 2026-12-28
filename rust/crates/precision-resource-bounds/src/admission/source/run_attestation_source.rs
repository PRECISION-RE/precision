use crate::{ResourceBound, ResourceLimit, RunAttestation, RunAttestationMemberError};
use precision_wire_model::{
    MemberVisitor, ModelVisitor, NodeVisitor, ObjectModelError, Projection, SourceContext,
    SourceMemberSlots, SourceModel, SourceNode, SourceShape, SourceShapeError, WireNode,
    WireObject, WireText, WireValue, project_model_value, visit_child_in,
};
use std::cell::RefCell;
use std::ops::ControlFlow;
use strum::{EnumCount, IntoEnumIterator};

mod limit_validation;
mod member_validation;

type AttestationMembers<'source> = SourceMemberSlots<'source, { ResourceBound::COUNT }>;

#[derive(Debug, bon::Builder)]
struct RunAttestationSource<'view, 'source> {
    context: SourceContext<'source>,
    occurrences: &'view AttestationMembers<'source>,
    capture: &'view precision_wire_model::TypedFailureCapture,
    #[builder(default)]
    failure: RefCell<Option<RunAttestationMemberError>>,
}

impl SourceModel for RunAttestation {
    type Error = ObjectModelError<RunAttestationMemberError>;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(
            |member, visitor| match member {
                RunAttestationMemberError::Limit { source, .. } => source
                    .visit_diagnostics(ResourceLimit::visit_source_failure_diagnostics, visitor),
                RunAttestationMemberError::Projection(_)
                | RunAttestationMemberError::UnknownName { .. } => Ok(ControlFlow::Continue(())),
            },
            visitor,
        )
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        // TODO: Retire consumed invocation setup separately from the live attestation view.
        let occurrences_bytes = attestation_occurrences_bytes()?;
        let occurrences_reservation = context.reserve(1, occurrences_bytes);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let occurrences_reservation = occurrences_reservation?;
        let outcome = precision_wire_model::with_typed_failure_state(
            (context, object, visitor, &occurrences_reservation),
            visit_attestation,
        )
        .map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ObjectModelError::UnreportedTypedFailure
            }
        });
        let outcome = match outcome {
            Err(source) => operation.fail(source).map(|_| Projection::Stopped),
            outcome => outcome,
        };
        drop(occurrences_reservation);
        if outcome.is_ok() && precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        outcome
    }
}

type AttestationState<'call, 'account, 'source, 'visitor> = (
    &'call SourceContext<'account>,
    &'source precision_wire_model::SourceObject<'source>,
    &'call mut ModelVisitor<'visitor>,
    &'call precision_wire_model::ScratchGrant<'account>,
);

fn attestation_occurrences_bytes() -> Result<u64, precision_wire_model::ProjectionError> {
    const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<AttestationMembers<'_>>(),
                size_of::<precision_wire_model::ScratchGrant<'_>>(),
                size_of::<precision_wire_model::TypedFailureCapture>(),
                size_of::<AttestationState<'_, '_, '_, '_>>(),
                size_of::<AttestationState<'_, '_, '_, '_>>(),
                size_of::<
                    fn(
                        &precision_wire_model::TypedFailureCapture,
                        AttestationState<'_, '_, '_, '_>,
                    )
                        -> Result<Projection, ObjectModelError<RunAttestationMemberError>>,
                >(),
                size_of::<Result<Projection, ObjectModelError<RunAttestationMemberError>>>(),
                size_of::<
                    Result<
                        Projection,
                        precision_wire_model::TypedFailureBoundaryError<
                            ObjectModelError<RunAttestationMemberError>,
                        >,
                    >,
                >(),
            ],
        )
    }
}

fn visit_attestation(
    capture: &precision_wire_model::TypedFailureCapture,
    (context, object, visitor, _occurrences_reservation): AttestationState<'_, '_, '_, '_>,
) -> Result<Projection, ObjectModelError<RunAttestationMemberError>> {
    let mut occurrences = AttestationMembers::new(object);
    // TODO: Admit the member validation attempt and its returned result before the call.
    let projected = member_validation::visit(context, object, &mut occurrences, capture)?;
    if projected == Projection::Stopped {
        return Ok(Projection::Stopped);
    }
    let bytes = match const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<RunAttestationSource<'_, '_>>(),
                size_of::<precision_wire_model::ScratchGrant<'_>>(),
            ],
        )
    } {
        Ok(bytes) => bytes,
        Err(source) => return select_attestation_failure(capture, source.into()),
    };
    let reservation = context.reserve(1, bytes);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let reservation = match reservation {
        Ok(reservation) => reservation,
        Err(source) => return select_attestation_failure(capture, source.into()),
    };
    let outcome = {
        // TODO: Admit the attestation view builder transitions and handoff before construction.
        let view = RunAttestationSource::builder()
            .context(*context)
            .occurrences(&occurrences)
            .capture(capture)
            .build();
        let outcome = visitor(&view);
        if let Some(source) = view.failure.into_inner() {
            Err(ObjectModelError::Declaration { source })
        } else {
            Ok(outcome.into())
        }
    };
    drop(reservation);
    if outcome.is_ok() && precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn select_attestation_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    source: ObjectModelError<RunAttestationMemberError>,
) -> Result<Projection, ObjectModelError<RunAttestationMemberError>> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    match capture.capture() {
        Ok(true) => Err(source),
        Ok(false) => Ok(Projection::Stopped),
        Err(source) => Err(source.into()),
    }
}

impl WireValue for RunAttestationSource<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for RunAttestationSource<'_, '_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        for (bound, occurrence) in ResourceBound::iter().zip(self.occurrences.members()) {
            let Some(occurrence) = occurrence else {
                continue;
            };
            // TODO: Admit replay callback construction and returned-result custody.
            match project_model_value::<ResourceLimit, _>(
                &self.context,
                &occurrence,
                &mut |value| {
                    visit_child_in(&self.context, value, &mut |node| {
                        visitor(WireText::Utf8(bound.name()), node)
                    })
                },
            ) {
                Ok(Projection::Completed) => {}
                Ok(Projection::Stopped) => return ControlFlow::Break(()),
                Err(source) => {
                    self.capture.retain_failure(
                        &self.failure,
                        || RunAttestationMemberError::Limit { bound, source },
                        RunAttestationMemberError::Projection,
                    );
                    return ControlFlow::Break(());
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        for (bound, occurrence) in ResourceBound::iter().zip(self.occurrences.members()) {
            let Some(occurrence) = occurrence else {
                continue;
            };
            // TODO: Admit represented-provider construction and returned-result custody.
            precision_wire_model::visit_represented_model_member::<ResourceLimit, _, _>(
                &self.context,
                &occurrence,
                WireText::Utf8(bound.name()),
                self.capture,
                &self.failure,
                |source| RunAttestationMemberError::Limit { bound, source },
                RunAttestationMemberError::Projection,
                visitor,
            )?;
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_typed_stop_precedes_shape_validation_and_visitor() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let context = SourceContext::refusing();
            let operation = precision_wire_model::ModelOperation::raw(&context);
            let projection = RunAttestation::with_source(&operation, SourceNode::Null, &mut |_| {
                panic!("visitor after typed stop")
            })
            .unwrap();
            assert_eq!(projection, Projection::Stopped);
            Err::<(), _>(std::io::Error::other("original attestation stop"))
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) = outcome else {
            panic!("original attestation stop was not returned")
        };
        assert_eq!(error.to_string(), "original attestation stop");
    }
}
