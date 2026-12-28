use std::{convert::Infallible, marker::PhantomData, ops::ControlFlow};

use super::ordered_set_source::{project_validated_set, sequence_from, validate_direct_set};
use super::{
    CollectionSourceError, ModelOperation, ModelVisitor, OrderedSetModelError, SourceConstruction,
    SourceContract, SourceModel, SourceNode,
};
use crate::{
    NodeVisitor, Projection, ProjectionError, SourceContext, WireNode, WireSequence, WireValue,
    checked_workspace_size, visit_child_in,
};

/// Source model for an ordered set whose constructed values usually fit a fixed array.
///
/// Its direct, independently constructed elements are validated in one pass and delivered
/// from those values. Longer sets and elements requiring other source entrances use the
/// ordinary ordered-set projection. The inline capacity does not constrain the input.
#[derive(Debug)]
pub struct InlineOrderedSetSource<T, const CAPACITY: usize>(PhantomData<fn() -> T>);

#[derive(Debug)]
struct InlineSetView<'view, 'account, T> {
    context: &'view SourceContext<'account>,
    elements: &'view [Option<T>],
}

impl<T: WireValue> WireValue for InlineSetView<'_, '_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: WireValue> WireSequence for InlineSetView<'_, '_, T> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        crate::traversal::root_protocol::child_outcome(
            self.visit_checked(visitor).map(Projection::from),
        )
    }
}

impl<T: WireValue> InlineSetView<'_, '_, T> {
    fn visit_checked(
        &self,
        visitor: &mut NodeVisitor<'_>,
    ) -> Result<ControlFlow<()>, ProjectionError> {
        if self.context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<(&Self, &mut NodeVisitor<'_>)>(),
                size_of::<std::slice::Iter<'_, Option<T>>>(),
                size_of::<Option<&T>>(),
                size_of::<Option<Result<ControlFlow<()>, ProjectionError>>>(),
                size_of::<Result<ControlFlow<(), ControlFlow<()>>, ProjectionError>>(),
            ],
        )?;
        let delivered = self.context.with_local_scratch(
            bytes,
            || {
                for element in self.elements.iter().map_while(Option::as_ref) {
                    if self.context.checkpoint()?.is_break()
                        || visit_child_in(self.context, element, visitor).is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                self.context.checkpoint()
            },
            std::convert::identity,
        )?;
        Ok(delivered.continue_value().unwrap_or(ControlFlow::Break(())))
    }
}

fn protocol_failure<E: std::error::Error + 'static>(
    source: ProjectionError,
) -> OrderedSetModelError<E> {
    OrderedSetModelError::Elements(CollectionSourceError::Producer(source))
}

impl<T, const CAPACITY: usize> SourceModel for InlineOrderedSetSource<T, CAPACITY>
where
    T: Copy + Ord + SourceConstruction<Value = T> + WireValue,
{
    type Error = OrderedSetModelError<T::Error>;

    fn classify_source_failure(source: &Self::Error) -> super::SourceFailureClass {
        source.classify(T::classify_source_failure)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut super::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        type Construction<E> = Result<ControlFlow<(), Option<Projection>>, E>;
        type Finished<E> = Result<ControlFlow<(), ControlFlow<(), Option<Projection>>>, E>;
        if T::SOURCE_CONTRACT != SourceContract::Direct || T::INHERITS_BUFFERED_OPERATION {
            return <std::collections::BTreeSet<T> as SourceModel>::with_source(
                operation, source, visitor,
            );
        }
        if crate::projection_checkpoint()
            .map_err(protocol_failure)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let sequence = sequence_from::<T::Error>(source)?;
        let context = operation.context();
        // The validation cursor has retired before the set view or the
        // enclosing construction result can be produced.
        let selected = size_of::<Option<Self::Error>>()
            + size_of::<Result<Projection, CollectionSourceError<Infallible>>>();
        let child = size_of::<Result<ControlFlow<(), T>, Self::Error>>();
        let validation = checked_workspace_size(
            selected.max(child) as u64,
            &[
                size_of::<super::CanonicalSequence<T>>(),
                size_of::<(usize, usize)>(),
                size_of::<bool>(),
                size_of::<(&mut [Option<T>; CAPACITY], &mut bool)>(),
            ],
        )
        .map_err(protocol_failure)?;
        let delivery = checked_workspace_size(
            0,
            &[
                size_of::<InlineSetView<'_, '_, T>>(),
                size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            ],
        )
        .map_err(protocol_failure)?;
        let reply = size_of::<Result<Projection, Self::Error>>()
            .max(size_of::<Option<Construction<Self::Error>>>())
            .max(size_of::<Finished<Self::Error>>()) as u64;
        let bytes = checked_workspace_size(
            validation.max(delivery).max(reply),
            &[
                size_of::<[Option<T>; CAPACITY]>(),
                size_of::<Option<crate::TypedFailureCapture>>(),
                size_of::<(
                    &ModelOperation<'_, '_, '_, Self::Error>,
                    &mut ModelVisitor<'_>,
                    &super::SourceSequence<'_>,
                    &SourceContext<'_>,
                )>(),
            ],
        )
        .map_err(protocol_failure)?;
        let projected = operation.with_local_construction(
            bytes,
            |_| {
                let mut elements = [None; CAPACITY];
                let mut overflow = false;
                let validated =
                    validate_direct_set::<T>(operation, sequence, &mut |index, value| {
                        if let Some(slot) = elements.get_mut(index) {
                            *slot = Some(*value);
                        } else {
                            overflow = true;
                        }
                    })?;
                if validated == Projection::Stopped
                    || context.checkpoint().map_err(protocol_failure)?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                if overflow {
                    return Ok(ControlFlow::Continue(None));
                }
                let view = InlineSetView {
                    context,
                    elements: &elements,
                };
                if visitor(&view).is_break()
                    || context.checkpoint().map_err(protocol_failure)?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                Ok(ControlFlow::Continue(Some(Projection::Completed)))
            },
            protocol_failure,
            || protocol_failure(ProjectionError::UnreportedTypedFailure),
        )?;
        match projected {
            ControlFlow::Break(()) => Ok(Projection::Stopped),
            ControlFlow::Continue(Some(projected)) => Ok(projected),
            ControlFlow::Continue(None) => project_validated_set::<T>(operation, source, visitor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

    #[derive(Debug)]
    struct StoppedAccount;

    impl ScratchAccount for StoppedAccount {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {}

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }

        fn checkpoint(&self) -> ControlFlow<()> {
            ControlFlow::Break(())
        }
    }

    #[test]
    fn empty_retained_set_delivery_observes_a_stop_from_its_account() {
        let context = SourceContext::charged(&StoppedAccount);
        let view = InlineSetView::<u8> {
            context: &context,
            elements: &[],
        };
        let emitted = view.visit_elements(&mut |_| panic!("empty set produced an element"));
        assert!(emitted.is_break());
    }
}
