use std::collections::BTreeSet;
use std::ops::ControlFlow;

use super::{
    CanonicalSequence, CollectionSourceError, ModelOperation, ModelVisitor, OrderedSetModelError,
    SourceConstruction, SourceModel, SourceNode, SourceSequence, SourceShape, SourceShapeError,
    visit_source_sequence_in,
};
use crate::{Projection, ProjectionError};

fn projection_stopped<E: std::error::Error + 'static>() -> Result<bool, OrderedSetModelError<E>> {
    crate::projection_checkpoint()
        .map(|outcome| outcome.is_break())
        .map_err(|source| {
            OrderedSetModelError::Elements(super::CollectionSourceError::Producer(source))
        })
}

/// A set is written as the array of its elements in strictly increasing order.
///
/// The elements are constructed one at a time, only to be compared with their predecessor, so the state is one
/// element whatever the length. A spelling in another order, or with a repeated element, is the same set under
/// serde and a refusal here: the order is part of the canonical form, and validation does not reorder.
impl<T> SourceModel for BTreeSet<T>
where
    T: SourceConstruction<Value = T> + Ord,
{
    type Error = OrderedSetModelError<<T as SourceModel>::Error>;

    fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify(T::classify_source_failure)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
    }

    fn with_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let sequence = sequence_from::<T::Error>(source)?;
        if validate_direct_set::<T>(operation, sequence, &mut |_, _| {})? == Projection::Stopped {
            return Ok(Projection::Stopped);
        }
        project_validated_set::<T>(operation, source, visitor)
    }
}

pub(super) fn sequence_from<E: std::error::Error + 'static>(
    source: SourceNode<'_>,
) -> Result<&SourceSequence<'_>, OrderedSetModelError<E>> {
    match source {
        SourceNode::Sequence(sequence) => Ok(sequence),
        _ => Err(SourceShapeError::Mismatch {
            expected: SourceShape::Sequence,
            found: source.shape(),
        }
        .into()),
    }
}

pub(super) fn validate_direct_set<T>(
    operation: &ModelOperation<'_, '_, '_, OrderedSetModelError<T::Error>>,
    sequence: &SourceSequence<'_>,
    retain: &mut impl FnMut(usize, &T),
) -> Result<Projection, OrderedSetModelError<T::Error>>
where
    T: SourceConstruction<Value = T> + Ord,
{
    let mut order = CanonicalSequence::new();
    let mut index = 0_usize;
    let mut failure = None;
    // TODO: Admit the indexed child mapper and returned-value custody before construction.
    let outcome = visit_source_sequence_in(operation.context(), sequence, &mut |element| {
        let current = index;
        let Some(next) = index.checked_add(1) else {
            let source = OrderedSetModelError::Elements(CollectionSourceError::Producer(
                ProjectionError::WorkspaceSizeOverflow,
            ));
            if let Err(source) = operation.fail(source) {
                failure = Some(source);
            }
            return Ok(ControlFlow::Break(()));
        };
        index = next;
        let value = match operation.with_child(
            |source| {
                OrderedSetModelError::Elements(CollectionSourceError::Element {
                    index: current,
                    source,
                })
            },
            |child| T::construct_direct(child, element),
        ) {
            Ok(ControlFlow::Continue(value)) => value,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => {
                failure = Some(source);
                return Ok(ControlFlow::Break(()));
            }
        };
        retain(current, &value);
        order.admit(value);
        Ok::<_, std::convert::Infallible>(ControlFlow::Continue(()))
    });
    if let Some(source) = failure {
        return Err(source);
    }
    match outcome {
        Err(source) => operation
            .fail(OrderedSetModelError::Elements(widen_collection_failure(
                source,
            )))
            .map(|_| Projection::Stopped),
        Ok(Projection::Stopped) => Ok(Projection::Stopped),
        Ok(Projection::Completed) => match order.check() {
            Ok(()) => Ok(Projection::Completed),
            Err(source) => operation.fail(source.into()).map(|_| Projection::Stopped),
        },
    }
}

pub(super) fn project_validated_set<T>(
    operation: &ModelOperation<'_, '_, '_, OrderedSetModelError<T::Error>>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, OrderedSetModelError<T::Error>>
where
    T: SourceModel,
{
    if projection_stopped()? {
        return Ok(Projection::Stopped);
    }
    // TODO: Admit child mapping and returned-value custody under the original context.
    operation
        .with_child(OrderedSetModelError::Projection, |child| {
            <Vec<T> as SourceModel>::with_source(child, source, visitor).map(ControlFlow::Continue)
        })
        .map(|outcome| match outcome {
            ControlFlow::Continue(projected) => projected,
            ControlFlow::Break(()) => Projection::Stopped,
        })
}

/// The acquired form of the same set: the elements are compared in the order they are written, then projected.
impl<T> super::BufferedSourceModel for BTreeSet<T>
where
    T: super::BufferedSourceConstruction<Value = T> + Ord,
{
    type Error =
        OrderedSetModelError<crate::BufferedModelError<<T as super::BufferedSourceModel>::Error>>;

    fn classify_buffered_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify(|source| match source {
            crate::BufferedModelError::Acquisition { .. } => crate::SourceFailureClass::Operational,
            crate::BufferedModelError::Domain { source } => T::classify_buffered_failure(source),
        })
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(
            |source, visitor| match source {
                crate::BufferedModelError::Acquisition { .. } => Ok(ControlFlow::Continue(())),
                crate::BufferedModelError::Domain { source } => {
                    T::visit_buffered_failure_diagnostics(source, visitor)
                }
            },
            visitor,
        )
    }

    fn with_buffered_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: super::BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Sequence(sequence) = source.node() else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Sequence,
                found: source.node().shape(),
            }
            .into());
        };
        let context = operation.context();
        let mut order = CanonicalSequence::new();
        let mut index = 0_usize;
        let mut failure = None;
        // TODO: Admit the indexed child mapper and returned-value custody before construction.
        let outcome = visit_source_sequence_in(context, sequence, &mut |element| {
            let current = index;
            let Some(next) = index.checked_add(1) else {
                let source =
                    OrderedSetModelError::Elements(super::CollectionSourceError::Producer(
                        crate::ProjectionError::WorkspaceSizeOverflow,
                    ));
                if let Err(source) = operation.fail(source) {
                    failure = Some(source);
                }
                return Ok(ControlFlow::Break(()));
            };
            index = next;
            let member = match operation.with_child(
                |source| {
                    OrderedSetModelError::Elements(super::CollectionSourceError::Element {
                        index: current,
                        source: crate::BufferedModelError::Domain { source },
                    })
                },
                |child| {
                    <T as super::BufferedSourceConstruction>::construct_buffered(
                        child,
                        super::BufferedSource::new(element),
                    )
                },
            ) {
                Ok(ControlFlow::Continue(member)) => member,
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => {
                    failure = Some(source);
                    return Ok(ControlFlow::Break(()));
                }
            };
            order.admit(member);
            Ok::<_, std::convert::Infallible>(ControlFlow::Continue(()))
        });
        if let Some(source) = failure {
            return Err(source);
        }
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(source) => {
                return operation
                    .fail(OrderedSetModelError::Elements(widen_collection_failure(
                        source,
                    )))
                    .map(|_| Projection::Stopped);
            }
        };
        if outcome == Projection::Stopped {
            return Ok(Projection::Stopped);
        }
        if let Err(source) = order.check() {
            return operation.fail(source.into()).map(|_| Projection::Stopped);
        }
        drop(order);
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        // TODO: Admit child mapping and returned-value custody under the original context.
        operation
            .with_child(OrderedSetModelError::Projection, |child| {
                <Vec<T> as super::BufferedSourceModel>::with_buffered_source(child, source, visitor)
                    .map(ControlFlow::Continue)
            })
            .map(|outcome| match outcome {
                ControlFlow::Continue(projected) => projected,
                ControlFlow::Break(()) => Projection::Stopped,
            })
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "a conversion of the failure consumes it"
)]
fn widen_collection_failure<E: std::error::Error + 'static>(
    source: super::CollectionSourceError<std::convert::Infallible>,
) -> super::CollectionSourceError<E> {
    match source {
        super::CollectionSourceError::Element { source, .. } => match source {},
        super::CollectionSourceError::Projection { index, source } => {
            super::CollectionSourceError::Projection { index, source }
        }
        super::CollectionSourceError::Producer(source) => {
            super::CollectionSourceError::Producer(source)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{BufferedSource, BufferedSourceModel};

    #[test]
    fn prior_typed_stop_precedes_direct_and_buffered_shape_checks() {
        let context = crate::SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                <BTreeSet<u8> as SourceModel>::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| panic!("stopped direct visitor")
                ),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                <BTreeSet<u8> as BufferedSourceModel>::with_buffered_source(
                    &crate::ModelOperation::raw(&context),
                    BufferedSource::new(SourceNode::Null),
                    &mut |_| panic!("stopped buffered visitor")
                ),
                Ok(Projection::Stopped)
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
