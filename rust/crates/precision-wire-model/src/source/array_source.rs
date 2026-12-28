use std::ops::ControlFlow;

use super::sequence_source::with_sequence_view;
use super::{
    ArrayModelError, ModelVisitor, SequenceModelError, SourceModel, SourceNode, SourceShape,
    SourceShapeError, project_model_value, visit_source_element_occurrences_in,
};
use crate::{Buffered, BufferedModelError, BufferedSource, BufferedSourceModel, Projection};

/// A fixed-length array accepts exactly `N` elements, each validated by its element model.
impl<T: SourceModel, const N: usize> SourceModel for [T; N] {
    type Error = ArrayModelError<T::Error>;

    fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
        match source {
            ArrayModelError::Length { .. } => crate::SourceFailureClass::SemanticRejection,
            ArrayModelError::Sequence(source) => source.classify(T::classify_source_failure),
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match source {
            ArrayModelError::Length { .. } => Ok(ControlFlow::Continue(())),
            ArrayModelError::Sequence(source) => {
                source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
            }
        }
    }

    fn with_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if crate::projection_checkpoint()
            .map_err(|source| ArrayModelError::Sequence(SequenceModelError::Projection(source)))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Sequence(sequence) = source else {
            return Err(ArrayModelError::Sequence(SequenceModelError::Shape(
                SourceShapeError::Mismatch {
                    expected: SourceShape::Sequence,
                    found: source.shape(),
                },
            )));
        };
        let context = operation.context();
        let _count = context
            .reserve(
                1,
                (size_of::<usize>() + size_of::<crate::ScratchGrant<'_>>()) as u64,
            )
            .map_err(|source| ArrayModelError::Sequence(SequenceModelError::Scratch(source)))?;
        let outcome = validate_array::<T, N>(operation, sequence, visitor);
        match outcome {
            Err(source) => operation.fail(source).map(|_| Projection::Stopped),
            outcome => outcome,
        }
    }
}

fn validate_array<'source, T: SourceModel, const N: usize>(
    operation: &crate::ModelOperation<'_, '_, '_, ArrayModelError<T::Error>>,
    sequence: &'source super::SourceSequence<'source>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ArrayModelError<T::Error>> {
    // Elements past the declared length are counted but not validated: the length is refused.
    // TODO: Admit the element callback and select nested failures before their local grants retire.
    let context = operation.context();
    let mut count = 0_usize;
    let validated = visit_source_element_occurrences_in(context, sequence, &mut |occurrence, _| {
        let index = count;
        count += 1;
        if index >= N {
            return Ok(ControlFlow::Continue(()));
        }
        project_model_value::<T, _>(context, &occurrence, &mut |_| ControlFlow::Continue(()))
            .map(ControlFlow::from)
    })
    .map_err(|cause| ArrayModelError::Sequence(SequenceModelError::Elements(cause)))?;
    if validated == Projection::Stopped {
        return Ok(Projection::Stopped);
    }
    if count != N {
        return Err(ArrayModelError::Length {
            expected: N,
            actual: count,
        });
    }
    operation
        .with_child(ArrayModelError::Sequence, |child| {
            with_sequence_view::<T>(child, sequence, visitor).map(ControlFlow::Continue)
        })
        .map(|outcome| match outcome {
            ControlFlow::Continue(projected) => projected,
            ControlFlow::Break(()) => Projection::Stopped,
        })
}

impl<T: BufferedSourceModel, const N: usize> BufferedSourceModel for [T; N] {
    type Error = ArrayModelError<BufferedModelError<T::Error>>;

    fn classify_buffered_failure(source: &Self::Error) -> crate::SourceFailureClass {
        <[super::Buffered<T>; N] as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        <[super::Buffered<T>; N] as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <[Buffered<T>; N] as SourceModel>::with_source(operation, source.node(), visitor)
    }
}
