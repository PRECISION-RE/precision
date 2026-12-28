use std::cell::RefCell;
use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;
use std::ops::ControlFlow;

use super::{
    ModelVisitor, SequenceModelError, SourceModel, SourceNode, SourceSequence, SourceShape,
    SourceShapeError, project_model_value, visit_source_element_occurrences_in,
};
use crate::{
    NodeVisitor, Projection, SourceContext, WireNode, WireSequence, WireValue, visit_child_in,
};

#[derive(bon::Builder)]
pub(super) struct SequenceSource<'source, 'scope, T: SourceModel> {
    sequence: &'source SourceSequence<'source>,
    context: SourceContext<'source>,
    capture: &'scope crate::TypedFailureCapture,
    #[builder(default)]
    pub(super) failure: RefCell<Option<SequenceModelError<T::Error>>>,
    #[builder(default)]
    model: PhantomData<fn() -> T>,
}

impl<T: SourceModel> fmt::Debug for SequenceSource<'_, '_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SequenceSource")
            .finish_non_exhaustive()
    }
}

impl<T: SourceModel> SourceModel for Vec<T> {
    type Error = SequenceModelError<T::Error>;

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
        if crate::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Sequence(sequence) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Sequence,
                found: source.shape(),
            }
            .into());
        };
        let context = operation.context();
        // TODO: Transfer indexed validation failures before their local grants retire.
        let validated = visit_sequence_models::<T>(
            context,
            sequence,
            &mut |_| ControlFlow::Continue(()),
            T::direct_validation(),
        )?;
        if validated == Projection::Stopped {
            return Ok(Projection::Stopped);
        }
        with_sequence_view::<T>(operation, sequence, visitor)
    }
}

/// Bytes of the frame that visits a whole sequence on an account that keeps its checkpoint local.
///
/// `validated` says that each element is validated and none is delivered.
fn sequence_frame_bytes<T: SourceModel>(validated: bool) -> Result<u64, crate::ProjectionError> {
    use crate::{
        CollectionSourceError, ModelProjectionError, ModelVisitError, TypedFailureCapture,
    };
    type ModelError<Model> = ModelProjectionError<<Model as SourceModel>::Error>;
    type SequenceError<Model> = CollectionSourceError<ModelError<Model>>;

    let model_bytes = if validated {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<(
                    crate::DirectSourceValidation<T::Error>,
                    crate::ModelOperation<'_, '_, '_, T::Error>,
                )>(),
                size_of::<Result<ControlFlow<()>, T::Error>>(),
                size_of::<Result<ControlFlow<(), T>, T::Error>>(),
                size_of::<T>(),
            ],
        )?
    } else {
        crate::checked_workspace_size(
            0,
            &[size_of::<
                Result<Projection, ModelVisitError<T::Error, Infallible>>,
            >()],
        )?
    };
    crate::checked_workspace_size(
        model_bytes,
        &[
            size_of::<Option<crate::DirectSourceValidation<T::Error>>>(),
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<(&SourceContext<'_>, &mut ModelVisitor<'_>)>(),
            size_of::<&SourceSequence<'_>>(),
            size_of::<crate::SourcePosition>(),
            size_of::<&mut ModelVisitor<'_>>(),
            size_of::<SourceNode<'_>>(),
            size_of::<Result<ControlFlow<()>, ModelError<T>>>(),
            size_of::<Result<Projection, SequenceError<T>>>(),
            size_of::<Result<ControlFlow<(), Projection>, SequenceError<T>>>(),
        ],
    )
}

fn visit_sequence_models<T: SourceModel>(
    context: &SourceContext<'_>,
    sequence: &SourceSequence<'_>,
    visitor: &mut ModelVisitor<'_>,
    validation: Option<crate::DirectSourceValidation<T::Error>>,
) -> Result<Projection, crate::CollectionSourceError<crate::ModelProjectionError<T::Error>>> {
    use crate::{
        CollectionSourceError, ModelProjectionError, ModelVisitError, TypedFailureCapture,
    };

    let local_progress = if T::SOURCE_CONTRACT == crate::SourceContract::Direct
        && sequence.provider().can_reuse_delivered_element_root()
    {
        context
            .local_source_checkpoint()
            .map_err(CollectionSourceError::Producer)?
    } else {
        None
    };
    if local_progress.is_none() {
        return visit_source_element_occurrences_in(context, sequence, &mut |occurrence, _| {
            project_model_value::<T, _>(context, &occurrence, visitor).map(ControlFlow::from)
        });
    }
    if local_progress == Some(ControlFlow::Break(())) {
        return Ok(Projection::Stopped);
    }
    let bytes =
        sequence_frame_bytes::<T>(validation.is_some()).map_err(CollectionSourceError::Producer)?;
    let mut capture = None;
    let projected = context.with_local_scratch(
        bytes,
        || {
            let capture = capture.insert(TypedFailureCapture::new());
            match visit_source_element_occurrences_in(context, sequence, &mut |occurrence, node| {
                let checkpoint = sequence
                    .provider()
                    .checkpoint_delivered_element_root(occurrence.position());
                if checkpoint.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                if let Some(validate) = validation {
                    let operation = crate::ModelOperation::raw(context);
                    let validated = validate(&operation, node)
                        .map_err(|source| ModelProjectionError::Domain { source })?;
                    return if validated.is_break() {
                        Ok(validated)
                    } else {
                        context
                            .require_local_source_checkpoint()
                            .map_err(ModelProjectionError::from)
                    };
                }
                match crate::try_project_local_model_source::<T, Infallible>(
                    context,
                    node,
                    &mut |value| Ok(visitor(value)),
                ) {
                    Ok(projected) => Ok(projected.into()),
                    Err(ModelVisitError::Model(source)) => Err(source),
                    Err(ModelVisitError::Visitor { source }) => match source {},
                }
            }) {
                Ok(projected) => Ok(projected),
                Err(source) => match capture.capture() {
                    Ok(true) => Err(source),
                    Ok(false) => Ok(Projection::Stopped),
                    Err(prior) => Err(CollectionSourceError::Producer(prior)),
                },
            }
        },
        CollectionSourceError::Producer,
    )?;
    Ok(match projected {
        ControlFlow::Continue(projected) => projected,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

pub(super) fn with_sequence_view<T: SourceModel>(
    model: &crate::ModelOperation<'_, '_, '_, SequenceModelError<T::Error>>,
    sequence: &SourceSequence<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, SequenceModelError<T::Error>> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let context = model.context();
    let visit = |capture: &crate::TypedFailureCapture| {
        let view = SequenceSource::<T>::builder()
            .sequence(sequence)
            .context(*context)
            .capture(capture)
            .build();
        let outcome = visitor(&view);
        if let Some(error) = view.failure.into_inner() {
            return Err(error);
        }
        if capture.owns_stop() {
            return Err(SequenceModelError::UnreportedTypedFailure);
        }
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(outcome.into()))
    };
    let projection_error = |source| match source {
        crate::ProjectionError::Scratch(source) => source.into(),
        source => source.into(),
    };
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<SequenceSource<'_, '_, T>>(),
            size_of::<Option<crate::TypedFailureCapture>>(),
            size_of::<Result<ControlFlow<(), Projection>, SequenceModelError<T::Error>>>(),
            size_of::<
                Result<ControlFlow<(), ControlFlow<(), Projection>>, SequenceModelError<T::Error>>,
            >(),
            size_of::<Option<SequenceModelError<T::Error>>>(),
            size_of::<ControlFlow<()>>(),
            size_of_val(&visit),
        ],
    )
    .map_err(projection_error)?;
    let projected = model.with_local_construction(bytes, visit, projection_error, || {
        SequenceModelError::UnreportedTypedFailure
    })?;
    Ok(projected.continue_value().unwrap_or(Projection::Stopped))
}

impl<T: SourceModel> WireValue for SequenceSource<'_, '_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: SourceModel> WireSequence for SequenceSource<'_, '_, T> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        // TODO: Admit replay callback construction and returned-result custody.
        match visit_sequence_models::<T>(
            &self.context,
            self.sequence,
            &mut |value| visit_child_in(&self.context, value, visitor),
            None,
        ) {
            Ok(projected) => projected.into(),
            Err(source) => {
                // TODO: Select the exact nested failure without retaining a mutable borrow across capture.
                let mut first = self.failure.borrow_mut();
                if first.is_none() {
                    *first = match self.capture.capture() {
                        Ok(true) => Some(source.into()),
                        Ok(false) => None,
                        Err(source) => Some(source.into()),
                    };
                }
                ControlFlow::Break(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor};
    use std::cell::Cell;

    #[derive(Debug)]
    struct StoppedSequence<'scope>(&'scope crate::TypedFailureCapture);

    impl SourceProvider for StoppedSequence<'_> {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("stopped element was visited")
        }
    }

    impl SourceSequenceProvider for StoppedSequence<'_> {
        fn visit_element_positions(
            &self,
            _: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            assert_eq!(self.0.capture(), Ok(true));
            ControlFlow::Break(())
        }
    }

    #[derive(Debug, Default)]
    struct ChangingElement(Cell<usize>);

    impl SourceProvider for ChangingElement {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            let visits = self.0.get();
            self.0.set(visits + 1);
            if visits < 2 {
                visitor(SourceNode::Number("1"))
            } else {
                visitor(SourceNode::Text(crate::WireText::Utf8("invalid")))
            }
        }
    }

    impl SourceSequenceProvider for ChangingElement {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(0))
        }
    }

    #[test]
    fn stopped_validation_cannot_become_a_view_or_array_length_error() {
        for array in [false, true] {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let outcome = crate::with_typed_failure_scope(|capture| {
                let provider = StoppedSequence(capture);
                let root = crate::source_sequence_root(&provider, &mut |node| {
                    if array {
                        assert!(matches!(
                            <[u8; 1]>::with_source(
                                &crate::ModelOperation::raw(&context),
                                node,
                                &mut |_| panic!("stopped view")
                            ),
                            Ok(Projection::Stopped)
                        ));
                    } else {
                        assert!(matches!(
                            Vec::<u8>::with_source(
                                &crate::ModelOperation::raw(&context),
                                node,
                                &mut |_| panic!("stopped view")
                            ),
                            Ok(Projection::Stopped)
                        ));
                    }
                    ControlFlow::Break(())
                });
                assert!(root.is_break());
                assert_eq!(account.retained(), 1);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn nested_replay_keeps_the_original_indexed_element_failure() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let operation = crate::ModelOperation::raw(&context);
        let sibling = context.reserve(1, 1).unwrap();
        let provider = ChangingElement::default();
        let mut outcome = None;
        let _ = crate::source_sequence_root(&provider, &mut |node| {
            outcome = Some(Vec::<u8>::with_source(&operation, node, &mut |view| {
                let projection = crate::project(view, &mut |root| {
                    let WireNode::Sequence(sequence) = root else {
                        panic!("sequence view")
                    };
                    sequence.visit_elements(&mut |_| panic!("invalid element was delivered"))
                });
                assert!(matches!(projection, Ok(Projection::Stopped)));
                ControlFlow::Break(())
            }));
            ControlFlow::Continue(())
        });
        assert!(matches!(
            outcome.unwrap(),
            Err(SequenceModelError::Elements(
                super::super::CollectionSourceError::Element {
                    index: 0,
                    source: super::super::ModelProjectionError::Domain {
                        source: super::super::ScalarSourceError::Shape(
                            super::super::SourceShapeError::Mismatch {
                                expected: SourceShape::Number,
                                found: SourceShape::Text,
                            }
                        ),
                    },
                }
            ))
        ));
        assert_eq!(provider.0.get(), 4);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn prior_typed_stop_precedes_sequence_shape_validation() {
        let context = SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                Vec::<u8>::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| panic!("stopped view")
                ),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                <[u8; 1]>::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| panic!("stopped view")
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
