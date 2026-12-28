use std::cell::RefCell;
use std::fmt;
use std::ops::ControlFlow;

use precision_wire_model::{
    CanonicalSequence, CanonicalSequenceError, CollectionSourceError, ModelVisitor, NodeVisitor,
    ObjectModelError, Projection, SourceModel, SourceNode, SourceSequence, SourceShape,
    SourceShapeError, WireNode, WireSequence, WireValue, visit_child_in, visit_source_sequence_in,
};
use thiserror::Error;

use super::SelectedAnalysis;
use super::SelectedAnalysisSet;
use super::selected_analysis::SelectedAnalysisSourceError;

#[cfg(test)]
mod tests;

/// One source element refused by the selected-analysis set: its model or its designated namespace.
#[derive(Debug, Error)]
pub enum SelectedAnalysisSetItemError {
    /// The element is not a valid selected analysis.
    #[error("selected analysis element is invalid")]
    Element(#[source] ObjectModelError<SelectedAnalysisSourceError>),
}

/// Source failure of a selected-analysis set.
#[derive(Debug, Error)]
pub enum SelectedAnalysisSetSourceError {
    /// The source is not a sequence.
    #[error("invalid selected analysis set source representation")]
    Shape(#[from] SourceShapeError),
    /// An element is invalid or the sequence protocol failed.
    #[error("invalid selected analysis set source sequence")]
    Sequence(#[from] CollectionSourceError<SelectedAnalysisSetItemError>),
    /// The elements are not in strictly increasing namespace order.
    #[error("selected analysis set is out of canonical order")]
    Order(#[from] CanonicalSequenceError),
    /// A claimed typed stop had no original error at the operation boundary.
    #[error("selected analysis set typed stop has no returned cause")]
    UnreportedTypedFailure,
}

/// Borrowed selected-analysis set source: validated elements, projected without owned storage.
struct SelectedAnalysisSetSource<'source, 'scope> {
    context: ::precision_wire_model::SourceContext<'source>,
    sequence: &'source SourceSequence<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: RefCell<Option<SelectedAnalysisSetSourceError>>,
}

impl fmt::Debug for SelectedAnalysisSetSource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SelectedAnalysisSetSource")
            .finish_non_exhaustive()
    }
}

impl WireValue for SelectedAnalysisSetSource<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for SelectedAnalysisSetSource<'_, '_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected = visit_source_sequence_in(&self.context, self.sequence, &mut |element| {
            let mut flow = ControlFlow::Continue(());
            let outcome = <SelectedAnalysis as SourceModel>::with_source(
                &precision_wire_model::ModelOperation::raw(&self.context),
                element,
                &mut |view: &dyn WireValue| {
                    flow = visit_child_in(&self.context, view, visitor);
                    flow
                },
            );
            match outcome {
                Ok(Projection::Completed) => Ok(flow),
                Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                Err(source) => Err(SelectedAnalysisSetItemError::Element(source)),
            }
        });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                self.capture.retain_failure(
                    &self.failure,
                    || error.into(),
                    |source| {
                        SelectedAnalysisSetSourceError::Sequence(CollectionSourceError::Producer(
                            source,
                        ))
                    },
                );
                ControlFlow::Break(())
            }
        }
    }
}

/// Bytes of the frame that validates a selected set and delivers its view, `operation` being the closure's own.
fn selected_set_frame_bytes(operation: usize) -> Result<u64, SelectedAnalysisSetSourceError> {
    type Grant<'account> = precision_wire_model::ScratchGrant<'account>;

    // Validation retires the order state before the borrowed view is
    // created. The typed boundary moves the reply out of either phase.
    let validation = size_of::<CanonicalSequence<crate::NamespaceId>>()
        + size_of::<Result<Projection, CollectionSourceError<SelectedAnalysisSetItemError>>>();
    let delivery = size_of::<SelectedAnalysisSetSource<'_, '_>>() + size_of::<ControlFlow<()>>();
    let reply = size_of::<Result<Projection, SelectedAnalysisSetSourceError>>().max(size_of::<
        Result<
            Projection,
            precision_wire_model::TypedFailureBoundaryError<SelectedAnalysisSetSourceError>,
        >,
    >());
    let entering = size_of::<Result<Grant<'_>, precision_wire_model::ScratchRefusal>>()
        + size_of::<Result<ControlFlow<()>, SelectedAnalysisSetSourceError>>();
    let phase = (validation.max(delivery).max(reply)
        + size_of::<precision_wire_model::TypedFailureCapture>()
        + size_of::<Grant<'_>>())
    .max(entering);
    let bytes =
        precision_wire_model::checked_workspace_size(0, &[phase, operation]).map_err(|source| {
            SelectedAnalysisSetSourceError::Sequence(CollectionSourceError::Producer(source))
        })?;
    Ok(bytes)
}

impl SourceModel for SelectedAnalysisSet {
    type Error = SelectedAnalysisSetSourceError;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            SelectedAnalysisSetSourceError::Sequence(source) => source.visit_diagnostics(
                |item, visitor| match item {
                    SelectedAnalysisSetItemError::Element(source) => {
                        SelectedAnalysis::visit_source_failure_diagnostics(source, visitor)
                    }
                },
                visitor,
            ),
            SelectedAnalysisSetSourceError::Shape(_)
            | SelectedAnalysisSetSourceError::Order(_)
            | SelectedAnalysisSetSourceError::UnreportedTypedFailure => {
                Ok(ControlFlow::Continue(()))
            }
        }
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = model_operation.context();
        let checkpoint = || {
            precision_wire_model::projection_checkpoint().map_err(|source| {
                SelectedAnalysisSetSourceError::Sequence(CollectionSourceError::Producer(source))
            })
        };
        if checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Sequence(sequence) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Sequence,
                found: source.shape(),
            }
            .into());
        };
        let operation = |capture: &precision_wire_model::TypedFailureCapture| {
            {
                // Every element validates before the first order violation can win.
                let mut namespaces = CanonicalSequence::new();
                let outcome = visit_source_sequence_in(context, sequence, &mut |element| {
                    match <SelectedAnalysis as SourceModel>::with_source(
                        &precision_wire_model::ModelOperation::raw(context),
                        element,
                        &mut |_| ControlFlow::Continue(()),
                    ) {
                        Ok(Projection::Completed) => {
                            let ControlFlow::Continue(namespace) =
                                SelectedAnalysis::namespace_from_source(context, element)
                                    .map_err(SelectedAnalysisSetItemError::Element)?
                            else {
                                return Ok(ControlFlow::Break(()));
                            };
                            namespaces.admit(namespace);
                            Ok(ControlFlow::Continue(()))
                        }
                        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                        Err(source) => Err(SelectedAnalysisSetItemError::Element(source)),
                    }
                })?;
                if outcome == Projection::Stopped {
                    return Ok(Projection::Stopped);
                }
                namespaces.finish()?;
            }
            let view = SelectedAnalysisSetSource {
                context: *context,
                sequence,
                capture,
                failure: RefCell::new(None),
            };
            let outcome = visitor(&view);
            if let Some(error) = view.failure.into_inner() {
                return Err(error);
            }
            Ok(outcome.into())
        };
        let bytes = selected_set_frame_bytes(size_of_val(&operation))?;
        let reservation = context.reserve(1, bytes);
        if checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let reservation = reservation.map_err(|source| {
            SelectedAnalysisSetSourceError::Sequence(CollectionSourceError::Producer(source.into()))
        })?;
        let outcome =
            precision_wire_model::with_typed_failure_scope(operation).map_err(
                |error| match error {
                    precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                    precision_wire_model::TypedFailureBoundaryError::Unreported => {
                        SelectedAnalysisSetSourceError::UnreportedTypedFailure
                    }
                },
            );
        let outcome = match outcome {
            Ok(projection) => Ok(projection),
            Err(source) => model_operation.fail(source).map(|_| Projection::Stopped),
        };
        drop(reservation);
        if outcome.is_ok() && checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        outcome
    }
}
