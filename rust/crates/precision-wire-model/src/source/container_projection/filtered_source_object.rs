use std::ops::ControlFlow;

#[cfg(test)]
use crate::ScratchRefusal;
use crate::source::{
    SourceMemberResume, SourceObjectProvider, SourcePosition, SourceProvider, SourceVisitor,
};
use crate::{BufferedSourceError, ScratchGrant, SourceContext, WireText};

#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
struct FilteredSourceObject<'provider, 'account> {
    provider: &'provider dyn SourceObjectProvider,
    excluded: &'provider str,
    context: Option<SourceContext<'account>>,
    #[builder(name = residency)]
    _residency: Option<ScratchGrant<'account>>,
}

impl<'provider, 'account> FilteredSourceObject<'provider, 'account> {
    fn new(
        context: Option<&SourceContext<'account>>,
        provider: &'provider dyn SourceObjectProvider,
        excluded: &'provider str,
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
                .excluded(excluded)
                .maybe_context(context.copied())
                .maybe_residency(residency)
                .build(),
        ))
    }
}

impl SourceProvider for FilteredSourceObject<'_, '_> {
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

/// Bytes of the frame of one step of a filtered member walk, `Walk` being the walking object.
fn walk_bytes<Walk>() -> Result<u64, crate::ProjectionError> {
    crate::checked_workspace_size(
        0,
        &[
            size_of::<Option<SourceMemberResume>>(),
            size_of::<Option<SourceMemberResume>>(),
            size_of::<bool>(),
            size_of::<bool>(),
            size_of::<ControlFlow<()>>(),
            size_of::<Result<ControlFlow<(), bool>, crate::ProjectionError>>(),
            size_of::<Result<ControlFlow<(), ControlFlow<()>>, crate::ProjectionError>>(),
            size_of::<(
                &Walk,
                &SourceContext<'_>,
                &mut Option<SourceMemberResume>,
                &mut bool,
                &mut bool,
            )>(),
            size_of::<
                &mut dyn FnMut(WireText<'_>, SourcePosition, SourceMemberResume) -> ControlFlow<()>,
            >(),
            size_of::<(WireText<'_>, SourcePosition, SourceMemberResume)>(),
        ],
    )
}

impl SourceObjectProvider for FilteredSourceObject<'_, '_> {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.provider.visit_member_positions(&mut |name, position| {
            let excluded = match name.try_equals_with_context(self.excluded, self.context.as_ref())
            {
                Ok(ControlFlow::Continue(excluded)) => excluded,
                Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                Err(source) => {
                    crate::traversal::root_scope::record_fault(source);
                    return ControlFlow::Break(());
                }
            };
            if excluded {
                ControlFlow::Continue(())
            } else {
                visitor(name, position)
            }
        })
    }

    fn can_step_members(&self) -> bool {
        self.context.is_some() && self.provider.can_step_members()
    }

    fn visit_next_member_position(
        &self,
        previous: Option<SourceMemberResume>,
        visitor: &mut dyn FnMut(
            WireText<'_>,
            SourcePosition,
            SourceMemberResume,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let Some(context) = self.context.as_ref() else {
            return ControlFlow::Break(());
        };
        let bytes = walk_bytes::<Self>();
        let outcome = bytes.and_then(|bytes| {
            context.with_local_scratch(
                bytes,
                || {
                    let mut previous = previous;
                    loop {
                        let checkpoint = match context.local_source_checkpoint()? {
                            Some(checkpoint) => checkpoint,
                            None => context.checkpoint()?,
                        };
                        if checkpoint.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        let mut skipped = None;
                        let mut called = false;
                        let mut stopped = false;
                        let walked = self.provider.visit_next_member_position(
                            previous,
                            &mut |name, position, resume| {
                                if std::mem::replace(&mut called, true) {
                                    let cause = if stopped {
                                        crate::ProjectionError::ContinueAfterStop
                                    } else {
                                        crate::ProjectionError::RepeatedRoot
                                    };
                                    crate::traversal::root_scope::record_fault(cause);
                                    return ControlFlow::Break(());
                                }
                                let flow = match name.try_equals_in(self.excluded, context) {
                                    Ok(ControlFlow::Continue(true)) => {
                                        skipped = Some(resume);
                                        ControlFlow::Continue(())
                                    }
                                    Ok(ControlFlow::Continue(false)) => {
                                        visitor(name, position, resume)
                                    }
                                    Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                                    Err(source) => {
                                        crate::traversal::root_scope::record_fault(source);
                                        ControlFlow::Break(())
                                    }
                                };
                                stopped = flow.is_break();
                                flow
                            },
                        );
                        if stopped && walked.is_continue() {
                            return Err(crate::traversal::root_scope::record_fault(
                                crate::ProjectionError::ContinueAfterStop,
                            ));
                        }
                        if walked.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        let Some(resume) = skipped else {
                            return Ok(walked);
                        };
                        if previous.is_some_and(|previous| resume.start <= previous.start) {
                            return Err(crate::traversal::root_scope::record_fault(
                                crate::ProjectionError::RepeatedRoot,
                            ));
                        }
                        previous = Some(resume);
                    }
                },
                std::convert::identity,
            )
        });
        match outcome {
            Ok(ControlFlow::Continue(walked)) => walked,
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(source) => {
                crate::traversal::root_scope::record_fault(source);
                ControlFlow::Break(())
            }
        }
    }
}

pub(crate) fn filtered_source_object_root(
    provider: &dyn SourceObjectProvider,
    excluded: &str,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    match filtered_source_object_root_with_context(None, provider, excluded, visitor) {
        Ok(flow) => flow,
        Err(error) => {
            error.record_refusal();
            ControlFlow::Break(())
        }
    }
}

pub(super) const fn root_view_bytes() -> usize {
    size_of::<FilteredSourceObject<'_, '_>>() + size_of::<crate::SourceObject<'_>>()
}

pub(super) fn filtered_source_object_root_admitted(
    context: &SourceContext<'_>,
    provider: &dyn SourceObjectProvider,
    excluded: &str,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    let filtered = FilteredSourceObject::builder()
        .provider(provider)
        .excluded(excluded)
        .context(*context)
        .build();
    crate::source::source_roots::source_object_root(&filtered, visitor)
}

pub(super) fn filtered_source_object_root_with_context(
    context: Option<&SourceContext<'_>>,
    provider: &dyn SourceObjectProvider,
    excluded: &str,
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
                            &dyn SourceObjectProvider,
                            &str,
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
                            Ok(filtered_source_object_root_admitted(
                                context, provider, excluded, visitor,
                            ))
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
    let ControlFlow::Continue(filtered) = FilteredSourceObject::new(context, provider, excluded)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let outcome =
        crate::source::source_roots::source_object_root_with_context(context, &filtered, visitor);
    drop(filtered);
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
    use crate::SourceObject;
    use crate::source::test_support::{LimitedScratchAccount, NestedProvider, source_root_budget};
    use std::cell::Cell;

    #[derive(Debug, Default)]
    struct SteppedObject {
        active: Cell<bool>,
        steps: Cell<usize>,
    }

    impl SourceProvider for SteppedObject {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("a member-header walk does not open its value");
        }
    }

    impl SourceObjectProvider for SteppedObject {
        fn visit_member_positions(
            &self,
            _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            panic!("a stepped object can release each member separately");
        }

        fn can_step_members(&self) -> bool {
            true
        }

        fn visit_next_member_position(
            &self,
            previous: Option<SourceMemberResume>,
            visit: &mut dyn FnMut(
                WireText<'_>,
                SourcePosition,
                SourceMemberResume,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            assert!(!self.active.replace(true));
            self.steps.set(self.steps.get() + 1);
            let outcome = match previous.map(|previous| previous.start) {
                None => Some(("before", 10)),
                Some(10) => Some(("level", 20)),
                Some(20) => Some(("after", 30)),
                Some(30) => None,
                _ => panic!("the previous physical member header must be preserved"),
            }
            .map_or(ControlFlow::Continue(()), |(name, start)| {
                visit(
                    WireText::Utf8(name),
                    SourcePosition::new(start),
                    SourceMemberResume {
                        start,
                        end: start + 1,
                        container: None,
                    },
                )
            });
            self.active.set(false);
            outcome
        }
    }

    #[derive(Debug)]
    struct StepAccount<'source> {
        account: LimitedScratchAccount,
        source: &'source SteppedObject,
        stop_after_tag: bool,
    }

    impl crate::ScratchAccount for StepAccount<'_> {
        fn reserve(
            &self,
            count: u64,
            size: u64,
        ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
            self.account.reserve(count, size)
        }

        fn release(&self, token: crate::ReleaseToken, count: u64, size: u64) {
            self.account.release(token, count, size);
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.account.admit_entries(count)
        }

        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(if self.stop_after_tag && self.source.steps.get() == 2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        }
    }

    #[test]
    fn stepped_filter_releases_the_tag_step_and_keeps_the_next_header() {
        check_stepped_filter(false);
        check_stepped_filter(true);
    }

    fn check_stepped_filter(stop_after_tag: bool) {
        let source = SteppedObject::default();
        let account = StepAccount {
            account: LimitedScratchAccount::new(u64::MAX),
            source: &source,
            stop_after_tag,
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let outcome = filtered_source_object_root_with_context(
            Some(&context),
            &source,
            "level",
            &mut |node| {
                let crate::SourceNode::Object(object) = node else {
                    panic!("expected object")
                };
                assert!(object.can_step_members());
                let mut first = None;
                assert!(
                    object
                        .provider()
                        .visit_next_member_position(None, &mut |name, position, resume| {
                            assert!(matches!(name, WireText::Utf8("before")));
                            assert_eq!(position.value(), 10);
                            first = Some(resume);
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                );
                assert!(first.is_some());
                assert!(
                    object
                        .provider()
                        .visit_next_member_position(first, &mut |name, position, resume| {
                            assert!(
                                !stop_after_tag,
                                "an existing local stop precedes the next member"
                            );
                            assert!(matches!(name, WireText::Utf8("after")));
                            assert_eq!(position.value(), 30);
                            assert_eq!(resume.start, 30);
                            ControlFlow::Break(())
                        })
                        .is_break()
                );
                assert_eq!(source.steps.get(), if stop_after_tag { 2 } else { 3 });
                ControlFlow::Break(())
            },
        )
        .unwrap();
        assert!(outcome.is_break());
        assert_eq!(account.account.retained(), 32);
        drop(sibling);
        assert_eq!(account.account.retained(), 0);
    }

    #[test]
    fn filtered_view_and_opaque_handle_overlap_on_the_original_account() {
        let view = size_of::<FilteredSourceObject<'_, '_>>() as u64;
        let (construction, visitor) =
            source_root_budget::<&dyn SourceObjectProvider, SourceObject<'_>>();
        let bytes = view + construction;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let provider = NestedProvider::default();
            let effects = Cell::new(0);
            let outcome = filtered_source_object_root_with_context(
                Some(&context),
                &provider,
                "kind",
                &mut |node| {
                    assert!(matches!(node, crate::SourceNode::Object(_)));
                    assert_eq!(account.retained(), 32 + view + visitor);
                    effects.set(effects.get() + 1);
                    ControlFlow::Continue(())
                },
            );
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
    fn filtered_view_release_preserves_the_enclosing_typed_stop() {
        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = crate::source::test_support::LastReleaseStop::new(capture);
            let context = SourceContext::charged(&account);
            let provider = NestedProvider::default();
            let result = filtered_source_object_root_with_context(
                Some(&context),
                &provider,
                "kind",
                &mut |_| {
                    account.arm();
                    ControlFlow::Continue(())
                },
            );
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
