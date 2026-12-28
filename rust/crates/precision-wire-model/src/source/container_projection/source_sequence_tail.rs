use std::ops::ControlFlow;

#[cfg(test)]
use crate::ScratchRefusal;
use crate::source::{SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor};
use crate::{BufferedSourceError, ScratchGrant, SourceContext};

#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
struct SourceSequenceTail<'provider, 'account> {
    provider: &'provider dyn SourceSequenceProvider,
    #[builder(name = residency)]
    _residency: Option<ScratchGrant<'account>>,
}

impl<'provider, 'account> SourceSequenceTail<'provider, 'account> {
    fn new(
        context: Option<&SourceContext<'account>>,
        provider: &'provider dyn SourceSequenceProvider,
    ) -> Result<ControlFlow<(), Self>, crate::ProjectionError> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let residency = context
            .map(|context| {
                let bytes = u64::try_from(size_of::<Self>())
                    .map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)?;
                context
                    .reserve(1, bytes)
                    .map_err(crate::ProjectionError::from)
            })
            .transpose()
            .map_err(crate::traversal::root_scope::record_fault);
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .provider(provider)
                .maybe_residency(residency)
                .build(),
        ))
    }
}

impl SourceProvider for SourceSequenceTail<'_, '_> {
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        self.provider.buffered_consumption()
    }

    fn buffered_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        self.provider
            .buffered_normalization()
            .and_then(|normalized| normalized.forward(self.provider, self))
    }

    fn visit_staged_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        self.provider
            .visit_staged_source_position(position, visitor)
    }

    fn check_buffered_container(&self) -> Result<ControlFlow<()>, crate::BufferedSourceError> {
        self.provider.check_buffered_container()
    }

    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::BufferedSourceError> {
        self.provider
            .visit_buffered_source_position(position, visitor)
    }

    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.provider.visit_source_position(position, visitor)
    }
}

impl SourceSequenceProvider for SourceSequenceTail<'_, '_> {
    fn has_stable_elements(&self) -> bool {
        self.provider.has_stable_elements()
    }

    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let mut first = true;
        self.provider.visit_element_positions(&mut |position| {
            if first {
                first = false;
                ControlFlow::Continue(())
            } else {
                visitor(position)
            }
        })
    }
}

pub(crate) fn source_sequence_tail_root(
    provider: &dyn SourceSequenceProvider,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    match source_sequence_tail_root_with_context(None, provider, visitor) {
        Ok(flow) => flow,
        Err(error) => {
            error.record_refusal();
            ControlFlow::Break(())
        }
    }
}

pub(super) const fn root_view_bytes() -> usize {
    size_of::<SourceSequenceTail<'_, '_>>() + size_of::<crate::SourceSequence<'_>>()
}

pub(super) fn source_sequence_tail_root_admitted(
    provider: &dyn SourceSequenceProvider,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    let tail = SourceSequenceTail::builder().provider(provider).build();
    crate::source::source_roots::source_sequence_root(&tail, visitor)
}

pub(super) fn source_sequence_tail_root_with_context(
    context: Option<&SourceContext<'_>>,
    provider: &dyn SourceSequenceProvider,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    let _scope = context.map(|_| crate::traversal::root_scope::RootScope::enter());
    if let Some(context) = context {
        match context.local_source_checkpoint()? {
            Some(ControlFlow::Continue(())) => {
                let bytes = crate::checked_workspace_size(
                    0,
                    &[
                        root_view_bytes(),
                        size_of::<(
                            &SourceContext<'_>,
                            &dyn SourceSequenceProvider,
                            &mut SourceVisitor<'_>,
                        )>(),
                        size_of::<Result<ControlFlow<()>, BufferedSourceError>>(),
                        size_of::<Result<ControlFlow<(), ControlFlow<()>>, BufferedSourceError>>(),
                    ],
                )?;
                return context
                    .with_local_scratch(
                        bytes,
                        || {
                            if context
                                .require_local_source_checkpoint()
                                .map_err(crate::traversal::root_scope::record_fault)?
                                .is_break()
                            {
                                return Ok(ControlFlow::Break(()));
                            }
                            Ok(source_sequence_tail_root_admitted(provider, visitor))
                        },
                        BufferedSourceError::from,
                    )
                    .map(|projected| match projected {
                        ControlFlow::Continue(projected) => projected,
                        ControlFlow::Break(()) => ControlFlow::Break(()),
                    });
            }
            Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            None => {}
        }
    }
    let ControlFlow::Continue(tail) = SourceSequenceTail::new(context, provider)? else {
        return Ok(ControlFlow::Break(()));
    };
    let outcome =
        crate::source::source_roots::source_sequence_root_with_context(context, &tail, visitor);
    drop(tail);
    let checkpoint = crate::projection_checkpoint();
    match outcome {
        Err(source) => Err(source.into()),
        Ok(flow) => match checkpoint? {
            ControlFlow::Continue(()) => Ok(flow),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceSequence;
    use crate::source::test_support::{LimitedScratchAccount, NestedProvider};
    use std::cell::Cell;

    #[test]
    fn sequence_tail_and_opaque_handle_overlap_on_the_original_account() {
        let view = size_of::<SourceSequenceTail<'_, '_>>() as u64;
        let (construction, visitor) = crate::source::test_support::source_root_budget::<
            &dyn SourceSequenceProvider,
            SourceSequence<'_>,
        >();
        let bytes = view + construction;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let provider = NestedProvider::default();
            let effects = Cell::new(0);
            let outcome =
                source_sequence_tail_root_with_context(Some(&context), &provider, &mut |node| {
                    assert!(matches!(node, crate::SourceNode::Sequence(_)));
                    assert_eq!(account.retained(), 32 + view + visitor);
                    effects.set(effects.get() + 1);
                    ControlFlow::Continue(())
                });
            if limit == 32 + bytes {
                assert!(outcome.unwrap().is_continue());
                assert_eq!(effects.get(), 1);
            } else {
                assert!(matches!(
                    outcome,
                    Err(BufferedSourceError::Scratch(ScratchRefusal))
                ));
                assert_eq!(effects.get(), 0);
            }
            assert_eq!(provider.calls.get(), 0);
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn sequence_tail_release_preserves_the_enclosing_typed_stop() {
        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = crate::source::test_support::LastReleaseStop::new(capture);
            let context = SourceContext::charged(&account);
            let provider = NestedProvider::default();
            let result =
                source_sequence_tail_root_with_context(Some(&context), &provider, &mut |_| {
                    account.arm();
                    ControlFlow::Continue(())
                });
            assert!(matches!(result, Ok(ControlFlow::Break(()))));
            assert!(account.attempted());
            assert_eq!(account.live(), 0);
            assert_eq!(provider.calls.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
