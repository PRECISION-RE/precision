use std::cell::Cell;
use std::ops::ControlFlow;

use crate::{
    AcquiredSourcePosition, BufferedSourceError, ScratchGrant, SourceContext, SourceMemberResume,
    SourceObject, SourceObjectProvider, SourcePosition, SourceProvider, SourceSequence,
    SourceSequenceProvider, SourceVisitor, WireText,
};

#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
struct BufferedContainer<'provider, 'account, P: SourceProvider + ?Sized> {
    provider: &'provider P,
    consumption: crate::BufferedConsumption,
    #[builder(default)]
    failure: Cell<Option<BufferedSourceError>>,
    context: Option<SourceContext<'account>>,
    #[builder(default)]
    acquired_payload: bool,
    #[builder(name = residency)]
    _residency: Option<ScratchGrant<'account>>,
}

impl<'provider, 'account, P: SourceProvider + ?Sized> BufferedContainer<'provider, 'account, P> {
    fn new(
        context: Option<&SourceContext<'account>>,
        provider: &'provider P,
        consumption: crate::BufferedConsumption,
        acquired_payload: bool,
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
                .consumption(consumption)
                .acquired_payload(acquired_payload)
                .maybe_context(context.copied())
                .maybe_residency(residency)
                .build(),
        ))
    }
}

impl<P: SourceProvider + ?Sized> SourceProvider for BufferedContainer<'_, '_, P> {
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        self.consumption
    }

    fn buffered_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        self.context
            .map(|context| crate::BufferedNormalization::new(context, self.consumption, self))
    }

    fn visit_staged_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        self.visit_buffered_source_position(position, visitor)
            .map_err(Into::into)
    }

    fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
        self.provider.check_buffered_container()
    }
    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        if let Some(error) = crate::traversal::root_scope::pending_fault() {
            return Err(error.into());
        }
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        let mut consume = |node: crate::SourceNode<'_>| match with_consumption_source_root_in(
            self.context.as_ref(),
            node,
            self.consumption,
            true,
            visitor,
        ) {
            Ok(flow) => flow,
            Err(error) => {
                let first = error.record_refusal();
                self.failure.set(Some(first));
                ControlFlow::Break(())
            }
        };
        let reused = if self.acquired_payload {
            let acquired = AcquiredSourcePosition::new(position, self.provider);
            self.provider
                .visit_acquired_source_position(acquired, &mut consume)
        } else {
            None
        };
        let outcome = reused.unwrap_or_else(|| {
            self.provider
                .visit_buffered_source_position(position, &mut consume)
        });
        match outcome {
            Ok(flow) => match self.failure.get() {
                Some(error) => Err(error),
                None => Ok(flow),
            },
            Err(error) => {
                let first = error.record_refusal();
                self.failure.set(Some(first));
                Err(first)
            }
        }
    }
    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.failure.get().is_some() {
            return ControlFlow::Break(());
        }
        match self.visit_buffered_source_position(position, visitor) {
            Ok(flow) => flow,
            Err(_) => ControlFlow::Break(()),
        }
    }
}
impl<P: SourceObjectProvider + ?Sized> SourceObjectProvider for BufferedContainer<'_, '_, P> {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.provider.visit_member_positions(visitor)
    }

    fn can_step_members(&self) -> bool {
        self.provider.can_step_members()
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
        self.provider.visit_next_member_position(previous, visitor)
    }
}
impl<P: SourceSequenceProvider + ?Sized> SourceSequenceProvider for BufferedContainer<'_, '_, P> {
    fn has_stable_elements(&self) -> bool {
        self.provider.has_stable_elements()
    }

    fn can_step_elements(&self) -> bool {
        self.provider.can_step_elements()
    }

    fn next_element(
        &self,
        request: crate::SourceSequenceAdvance<'_>,
    ) -> ControlFlow<(), Option<crate::SourceChildResume>> {
        // The enclosing buffered sequence has checked its resume owner.
        // Only its coordinates cross this adapter. Value replay still uses
        // this buffer's original source normalization.
        self.provider.next_element(request)
    }

    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.provider.visit_element_positions(visitor)
    }
}

fn with_buffered_provider<P: SourceProvider + ?Sized>(
    context: Option<&SourceContext<'_>>,
    provider: &P,
    consumption: crate::BufferedConsumption,
    acquired_payload: bool,
    root_bytes: usize,
    project: impl FnOnce(
        &BufferedContainer<'_, '_, P>,
        bool,
    ) -> Result<ControlFlow<()>, BufferedSourceError>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    let _scope = context.map(|_| crate::traversal::root_scope::RootScope::enter());
    if let Some(context) = context {
        match context.local_source_checkpoint()? {
            Some(ControlFlow::Continue(())) => {
                return with_local_consumption(
                    context,
                    provider,
                    consumption,
                    acquired_payload,
                    root_bytes,
                    |buffered| {
                        if context
                            .require_local_source_checkpoint()
                            .map_err(crate::traversal::root_scope::record_fault)?
                            .is_break()
                        {
                            return Ok(ControlFlow::Break(()));
                        }
                        project(buffered, true)
                    },
                );
            }
            Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            None => {}
        }
    }
    let ControlFlow::Continue(buffered) =
        BufferedContainer::new(context, provider, consumption, acquired_payload)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let outcome = project(&buffered, false);
    finish_buffered(buffered, outcome)
}

fn finish_buffered<P: SourceProvider + ?Sized>(
    buffered: BufferedContainer<'_, '_, P>,
    outcome: Result<ControlFlow<()>, BufferedSourceError>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    let outcome = match buffered.failure.get() {
        Some(error) => Err(error),
        None => outcome,
    };
    let mut selected = crate::traversal::typed_failure_scope::TypedFailureScope::new();
    let outcome = match outcome {
        Err(source) => match selected.capture() {
            Ok(true) => Err(source),
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(fault) => Err(fault.into()),
        },
        Ok(flow) => Ok(flow),
    };
    drop(buffered);
    let checkpoint = crate::projection_checkpoint();
    match outcome {
        Err(source) => Err(source),
        Ok(flow) => match checkpoint? {
            ControlFlow::Continue(()) => Ok(flow),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        },
    }
}

pub(crate) fn buffered_filtered_source_root(
    context: Option<&SourceContext<'_>>,
    object: &SourceObject<'_>,
    excluded: &str,
    acquired_payload: bool,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    let provider = object.provider();
    if already_normalized(context, provider, crate::BufferedConsumption::Owned) {
        return super::filtered_source_object::filtered_source_object_root_with_context(
            context, provider, excluded, visitor,
        );
    }
    with_buffered_provider(
        context,
        provider,
        crate::BufferedConsumption::Owned,
        acquired_payload,
        super::filtered_source_object::root_view_bytes(),
        |buffered, admitted| match context.filter(|_| admitted) {
            Some(context) => Ok(
                super::filtered_source_object::filtered_source_object_root_admitted(
                    context, buffered, excluded, visitor,
                ),
            ),
            None => super::filtered_source_object::filtered_source_object_root_with_context(
                context, buffered, excluded, visitor,
            ),
        },
    )
}
pub(crate) fn buffered_sequence_tail_root(
    context: Option<&SourceContext<'_>>,
    sequence: &SourceSequence<'_>,
    acquired_payload: bool,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    let provider = sequence.provider();
    if already_normalized(context, provider, crate::BufferedConsumption::Owned) {
        return super::source_sequence_tail::source_sequence_tail_root_with_context(
            context, provider, visitor,
        );
    }
    with_buffered_provider(
        context,
        provider,
        crate::BufferedConsumption::Owned,
        acquired_payload,
        super::source_sequence_tail::root_view_bytes(),
        |buffered, admitted| {
            if admitted {
                Ok(
                    super::source_sequence_tail::source_sequence_tail_root_admitted(
                        buffered, visitor,
                    ),
                )
            } else {
                super::source_sequence_tail::source_sequence_tail_root_with_context(
                    context, buffered, visitor,
                )
            }
        },
    )
}

pub(in crate::source) fn with_consumption_source_root(
    source: crate::SourceNode<'_>,
    consumption: crate::BufferedConsumption,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    with_consumption_source_root_in(None, source, consumption, false, visitor)
}

pub(in crate::source) fn with_consumption_source_root_in(
    context: Option<&SourceContext<'_>>,
    source: crate::SourceNode<'_>,
    consumption: crate::BufferedConsumption,
    acquired_payload: bool,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    match context {
        Some(context) => with_scoped_consumption_source_root(
            context,
            source,
            consumption,
            acquired_payload,
            visitor,
        ),
        None => {
            with_unscoped_consumption_source_root(source, consumption, acquired_payload, visitor)
        }
    }
}

fn with_unscoped_consumption_source_root(
    source: crate::SourceNode<'_>,
    consumption: crate::BufferedConsumption,
    acquired_payload: bool,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    match source {
        crate::SourceNode::Object(object) => {
            let ControlFlow::Continue(buffered) =
                BufferedContainer::new(None, object.provider(), consumption, acquired_payload)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let outcome = crate::source::source_roots::source_object_root_with_context(
                None, &buffered, visitor,
            )
            .map_err(Into::into);
            finish_buffered(buffered, outcome)
        }
        crate::SourceNode::Sequence(sequence) => {
            let ControlFlow::Continue(buffered) =
                BufferedContainer::new(None, sequence.provider(), consumption, acquired_payload)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let outcome = crate::source::source_roots::source_sequence_root_with_context(
                None, &buffered, visitor,
            )
            .map_err(Into::into);
            finish_buffered(buffered, outcome)
        }
        scalar => Ok(visitor(scalar)),
    }
}

pub(in crate::source) fn with_locally_acquired_source_root(
    context: &SourceContext<'_>,
    source: crate::SourceNode<'_>,
    consumption: crate::BufferedConsumption,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    match source {
        crate::SourceNode::Object(_) | crate::SourceNode::Sequence(_) => {
            type Normalized = Result<ControlFlow<()>, BufferedSourceError>;
            let reply = size_of::<Option<Normalized>>().max(size_of::<
                Result<ControlFlow<(), ControlFlow<()>>, BufferedSourceError>,
            >());
            let bytes = crate::checked_workspace_size(
                scoped_consumption_root_frame_bytes()? as u64,
                &[
                    context.local_scratch_guard_bytes(),
                    reply,
                    size_of::<(
                        &SourceContext<'_>,
                        crate::SourceNode<'_>,
                        crate::BufferedConsumption,
                        &mut SourceVisitor<'_>,
                    )>(),
                ],
            )
            .map_err(crate::traversal::root_scope::record_fault)?;
            let normalized = context.with_local_scratch(
                bytes,
                || with_scoped_consumption_source_root(context, source, consumption, true, visitor),
                BufferedSourceError::from,
            )?;
            Ok(normalized
                .continue_value()
                .unwrap_or(ControlFlow::Break(())))
        }
        scalar => {
            let _scope = crate::traversal::root_scope::RootScope::enter();
            Ok(visitor(scalar))
        }
    }
}

pub(in crate::source) fn with_scoped_consumption_source_root(
    context: &SourceContext<'_>,
    source: crate::SourceNode<'_>,
    consumption: crate::BufferedConsumption,
    acquired_payload: bool,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    let _scope = crate::traversal::root_scope::RootScope::enter();
    match source {
        crate::SourceNode::Object(object) => {
            let provider = object.provider();
            if already_normalized(Some(context), provider, consumption) {
                return deliver_normalized(context, source, visitor);
            }
            with_local_consumption(
                context,
                provider,
                consumption,
                acquired_payload,
                size_of::<SourceObject<'_>>(),
                |buffered| {
                    crate::source::source_roots::source_object_root_with_context(
                        None, buffered, visitor,
                    )
                    .map_err(Into::into)
                },
            )
        }
        crate::SourceNode::Sequence(sequence) => {
            let provider = sequence.provider();
            if already_normalized(Some(context), provider, consumption) {
                return deliver_normalized(context, source, visitor);
            }
            with_local_consumption(
                context,
                provider,
                consumption,
                acquired_payload,
                size_of::<SourceSequence<'_>>(),
                |buffered| {
                    crate::source::source_roots::source_sequence_root_with_context(
                        None, buffered, visitor,
                    )
                    .map_err(Into::into)
                },
            )
        }
        scalar => Ok(visitor(scalar)),
    }
}

fn already_normalized<Provider: SourceProvider + ?Sized>(
    context: Option<&SourceContext<'_>>,
    provider: &Provider,
    consumption: crate::BufferedConsumption,
) -> bool {
    context.is_some_and(|context| {
        provider
            .buffered_normalization()
            .is_some_and(|normalized| normalized.matches(context, consumption, provider))
    })
}

fn deliver_normalized(
    context: &SourceContext<'_>,
    source: crate::SourceNode<'_>,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    if context.checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let flow = visitor(source);
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(flow)
}

fn with_local_consumption<P, Project>(
    context: &SourceContext<'_>,
    provider: &P,
    consumed: crate::BufferedConsumption,
    acquired_payload: bool,
    root_bytes: usize,
    project: Project,
) -> Result<ControlFlow<()>, BufferedSourceError>
where
    P: SourceProvider + ?Sized,
    Project: FnOnce(&BufferedContainer<'_, '_, P>) -> Result<ControlFlow<()>, BufferedSourceError>,
{
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<BufferedContainer<'_, '_, P>>(),
            size_of::<&P>(),
            size_of::<Project>(),
            size_of::<crate::BufferedConsumption>(),
            size_of::<bool>(),
            size_of::<crate::SourceNode<'_>>(),
            size_of::<&mut SourceVisitor<'_>>(),
            size_of::<Option<crate::TypedFailureCapture>>(),
            size_of::<Result<ControlFlow<()>, BufferedSourceError>>(),
            size_of::<Result<ControlFlow<(), ControlFlow<()>>, BufferedSourceError>>(),
            context.local_scratch_guard_bytes(),
            root_bytes,
        ],
    )
    .map_err(crate::traversal::root_scope::record_fault)?;
    let mut capture = None;
    let outcome = context.with_local_scratch(
        bytes,
        || {
            let capture = capture.insert(crate::TypedFailureCapture::new());
            let buffered = BufferedContainer::builder()
                .provider(provider)
                .consumption(consumed)
                .acquired_payload(acquired_payload)
                .maybe_context(Some(*context))
                .build();
            let outcome = project(&buffered);
            match finish_buffered(buffered, outcome) {
                Ok(flow) => Ok(flow),
                Err(source) => match capture.capture() {
                    Ok(true) => Err(source),
                    Ok(false) => Ok(ControlFlow::Break(())),
                    Err(prior) => Err(prior.into()),
                },
            }
        },
        BufferedSourceError::from,
    )?;
    Ok(outcome.continue_value().unwrap_or(ControlFlow::Break(())))
}

pub(in crate::source) fn scoped_consumption_root_frame_bytes()
-> Result<usize, crate::ProjectionError> {
    // The descendant guard owns the buffered container. A normalization
    // proof is consumed before delivery can return its outcome.
    let selection = size_of::<Option<crate::BufferedNormalization<'_>>>()
        .max(size_of::<Result<ControlFlow<()>, BufferedSourceError>>())
        .max(size_of::<Result<ControlFlow<()>, crate::ProjectionError>>());
    let bytes = crate::checked_workspace_size(
        0,
        &[
            selection,
            size_of::<crate::SourceNode<'_>>(),
            size_of::<&mut SourceVisitor<'_>>(),
            size_of::<&SourceContext<'_>>(),
            size_of::<&dyn SourceObjectProvider>().max(size_of::<&dyn SourceSequenceProvider>()),
            size_of::<crate::BufferedConsumption>(),
            size_of::<bool>(),
            size_of::<crate::traversal::root_scope::RootScope>(),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::NestedProvider;
    use crate::{
        BufferedSource, BufferedSourceModel, ModelProjectionError, ModelVisitor, Projection,
        SourceNode, project_buffered_model_source, project_source,
    };

    #[derive(Debug, bon::Builder)]
    #[builder(start_fn(vis = ""), builder_type(vis = ""))]
    struct ReleaseAttempt<'scope> {
        capture: &'scope crate::TypedFailureCapture,
        expected: Result<bool, crate::ProjectionError>,
        #[builder(default)]
        attempted: Cell<bool>,
    }

    impl crate::ScratchAccount for ReleaseAttempt<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
            Ok(crate::SourceScratchReceipt::raw())
        }

        fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
            self.attempted.set(true);
            assert_eq!(self.capture.capture(), self.expected);
        }

        fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
            Ok(())
        }
    }

    #[derive(Debug, Default)]
    struct LateProvider(Cell<usize>);
    impl SourceProvider for LateProvider {
        fn check_buffered_container(&self) -> Result<ControlFlow<()>, BufferedSourceError> {
            Ok(ControlFlow::Continue(()))
        }
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("plain derived replay must retain buffered representation")
        }
        fn visit_buffered_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            let call = self.0.get();
            self.0.set(call + 1);
            if call == 0 {
                Ok(visitor(SourceNode::Number("7")))
            } else {
                Err(BufferedSourceError::Acquisition(
                    crate::BufferedAcquisitionError::AcquisitionStopped { position },
                ))
            }
        }
    }
    impl SourceObjectProvider for LateProvider {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("ordinary"), SourcePosition::new(1))
        }
    }
    impl SourceSequenceProvider for LateProvider {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            if visitor(SourcePosition::new(0)).is_break() {
                return ControlFlow::Break(());
            }
            visitor(SourcePosition::new(1))
        }
    }

    #[test]
    fn buffered_container_keeps_its_actual_account_until_normalization_finishes() {
        use crate::source::test_support::LimitedScratchAccount;
        let provider = LateProvider::default();
        let bytes = size_of::<BufferedContainer<'_, '_, LateProvider>>() as u64;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let buffered = BufferedContainer::new(
                Some(&context),
                &provider,
                crate::BufferedConsumption::Owned,
                false,
            );
            if limit == 32 + bytes {
                let ControlFlow::Continue(buffered) = buffered.unwrap() else {
                    panic!("unexpected source stop");
                };
                assert_eq!(account.retained(), limit);
                assert_eq!(
                    buffered.buffered_consumption(),
                    crate::BufferedConsumption::Owned
                );
                drop(buffered);
            } else {
                assert!(matches!(
                    buffered,
                    Err(crate::ProjectionError::Scratch(crate::ScratchRefusal))
                ));
            }
            assert_eq!(provider.0.get(), 0);
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn container_frames_preserve_an_earlier_stop_through_admission() {
        use crate::source::test_support::StoppingScratchAccount;

        for refused in [false, true] {
            for owner in 0..3 {
                let outcome = crate::with_typed_failure_scope(|capture| {
                    let account = StoppingScratchAccount::new(capture, refused);
                    let context = SourceContext::charged(&account);
                    let sibling = context.reserve(1, 1).unwrap();
                    let provider = LateProvider::default();
                    account.arm();
                    let flow = match owner {
                        0 => with_buffered_provider(Some(&context), &provider, crate::BufferedConsumption::Owned, false, 0, |_, _| panic!("stopped container projection")),
                        1 => super::super::filtered_source_object::filtered_source_object_root_with_context(Some(&context), &provider, "kind", &mut |_| panic!("stopped filtered projection")),
                        _ => super::super::source_sequence_tail::source_sequence_tail_root_with_context(Some(&context), &provider, &mut |_| panic!("stopped sequence projection")),
                    }.unwrap();
                    assert!(flow.is_break());
                    assert_eq!(provider.0.get(), 0);
                    assert_eq!(account.retained(), 1);
                    drop(sibling);
                    assert_eq!(account.retained(), 0);
                    Err::<(), _>(std::io::Error::other("original container stop"))
                });
                assert!(
                    matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original container stop")
                );
            }
        }
    }

    #[test]
    fn buffered_residency_release_preserves_the_earlier_protocol_failure() {
        let result = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseAttempt::builder()
                .capture(capture)
                .expected(Err(crate::ProjectionError::ZeroRoot))
                .build();
            let context = SourceContext::charged(&account);
            let provider = LateProvider::default();
            let outcome = with_buffered_provider(
                Some(&context),
                &provider,
                crate::BufferedConsumption::Owned,
                false,
                0,
                |_, _| {
                    let error = crate::traversal::root_scope::record_fault(
                        crate::ProjectionError::ZeroRoot,
                    );
                    Err(error.into())
                },
            );
            assert!(matches!(
                outcome,
                Err(BufferedSourceError::Protocol(
                    crate::ProjectionError::ZeroRoot
                ))
            ));
            assert!(account.attempted.get());
            Ok::<_, std::io::Error>(())
        });
        assert!(result.is_ok());
    }

    #[test]
    fn buffered_residency_release_preserves_the_earlier_typed_stop() {
        use crate::ScratchRefusal;
        let result = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseAttempt::builder()
                .capture(capture)
                .expected(Ok(false))
                .build();
            let context = SourceContext::charged(&account);
            let provider = LateProvider::default();
            let outcome = with_buffered_provider(
                Some(&context),
                &provider,
                crate::BufferedConsumption::Owned,
                false,
                0,
                |_, _| {
                    assert_eq!(capture.capture(), Ok(true));
                    Err(BufferedSourceError::Scratch(ScratchRefusal))
                },
            );
            assert!(matches!(outcome, Ok(ControlFlow::Break(()))));
            assert!(account.attempted.get());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn buffered_residency_release_preserves_the_earlier_acquisition_failure() {
        let result = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseAttempt::builder()
                .capture(capture)
                .expected(Ok(false))
                .build();
            let context = SourceContext::charged(&account);
            let provider = LateProvider::default();
            let outcome = with_buffered_provider(
                Some(&context),
                &provider,
                crate::BufferedConsumption::Owned,
                false,
                0,
                |_, _| {
                    Err(BufferedSourceError::Acquisition(
                        crate::BufferedAcquisitionError::AcquisitionStopped {
                            position: SourcePosition::new(0),
                        },
                    ))
                },
            );
            assert!(matches!(
                outcome,
                Err(BufferedSourceError::Acquisition(
                    crate::BufferedAcquisitionError::AcquisitionStopped { .. }
                ))
            ));
            assert!(account.attempted.get());
            Ok::<_, std::io::Error>(())
        });
        assert!(result.is_ok());
    }

    #[test]
    fn scalar_acquisition_requires_no_container_normalization_grant() {
        use crate::source::test_support::LimitedScratchAccount;

        let account = LimitedScratchAccount::new(32);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let text = SourceNode::Text(WireText::Utf8("runtime_image"));
        let scalar = with_locally_acquired_source_root(
            &context,
            text,
            crate::BufferedConsumption::Owned,
            &mut |node| {
                assert!(matches!(
                    node,
                    SourceNode::Text(WireText::Utf8("runtime_image"))
                ));
                assert_eq!(account.retained(), 32);
                ControlFlow::Continue(())
            },
        );
        assert_eq!(scalar, Ok(ControlFlow::Continue(())));
        let provider = NestedProvider::default();
        let object = SourceObject::new(&provider);
        let nested = with_locally_acquired_source_root(
            &context,
            SourceNode::Object(&object),
            crate::BufferedConsumption::Owned,
            &mut |_| panic!("container normalization was not admitted"),
        );
        assert_eq!(
            nested,
            Err(BufferedSourceError::Scratch(crate::ScratchRefusal))
        );
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn filtered_source_object_reuses_normalization_only_for_the_same_account_and_mode() {
        use crate::source::test_support::LimitedScratchAccount;

        let first = LimitedScratchAccount::new(u64::MAX);
        let other = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&first);
        let other_context = SourceContext::charged(&other);
        let provider = NestedProvider::default();
        let object = SourceObject::new(&provider);
        let outcome = with_consumption_source_root_in(
            Some(&context),
            crate::SourceNode::Object(&object),
            crate::BufferedConsumption::Owned,
            false,
            &mut |node| {
                let crate::SourceNode::Object(object) = node else {
                    panic!("expected buffered object");
                };
                let provider = object.provider();
                let held = first.retained();
                assert!(held > 0);
                assert!(already_normalized(
                    Some(&context),
                    provider,
                    crate::BufferedConsumption::Owned
                ));
                assert!(!already_normalized(
                    Some(&context),
                    provider,
                    crate::BufferedConsumption::Referenced
                ));
                assert!(!already_normalized(
                    Some(&other_context),
                    provider,
                    crate::BufferedConsumption::Owned
                ));
                buffered_filtered_source_root(
                    Some(&context),
                    object,
                    "kind",
                    true,
                    &mut |filtered| {
                        let crate::SourceNode::Object(filtered) = filtered else {
                            panic!("expected filtered object");
                        };
                        assert!(already_normalized(
                            Some(&context),
                            filtered.provider(),
                            crate::BufferedConsumption::Owned
                        ));
                        let filtered_live = first.retained();
                        with_consumption_source_root_in(
                            Some(&context),
                            crate::SourceNode::Object(filtered),
                            crate::BufferedConsumption::Owned,
                            false,
                            &mut |_| {
                                assert_eq!(first.retained(), filtered_live);
                                ControlFlow::Continue(())
                            },
                        )
                        .unwrap()
                    },
                )
                .unwrap()
            },
        );
        assert_eq!(outcome.unwrap(), ControlFlow::Continue(()));
        assert_eq!(first.retained(), 0);
        assert_eq!(other.retained(), 0);
    }

    #[test]
    fn normalized_descendant_uses_the_original_live_account() {
        use crate::source::test_support::LimitedScratchAccount;
        let account = LimitedScratchAccount::new(4096);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let provider = NestedProvider::default();
        let object = SourceObject::new(&provider);
        let descendants = Cell::new(0);
        let outcome = with_consumption_source_root_in(
            Some(&context),
            SourceNode::Object(&object),
            crate::BufferedConsumption::Owned,
            false,
            &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("normalized object");
                };
                assert!(account.retained() > 32);
                let withheld = context.reserve(1, 4096 - account.retained()).unwrap();
                let flow = object.visit_member_occurrences(&mut |_, member| {
                    let outcome = member.visit_buffered_source_root(&mut |_| {
                        descendants.set(descendants.get() + 1);
                        ControlFlow::Continue(())
                    });
                    assert_eq!(
                        outcome,
                        Err(BufferedSourceError::Scratch(crate::ScratchRefusal))
                    );
                    ControlFlow::Break(())
                });
                drop(withheld);
                flow
            },
        );
        assert_eq!(
            outcome,
            Err(BufferedSourceError::Scratch(crate::ScratchRefusal))
        );
        assert_eq!(provider.calls.get(), 1);
        assert_eq!(descendants.get(), 0);
        assert_eq!(account.retained(), 32);
        assert!(crate::projection_checkpoint().unwrap().is_continue());

        let outcome = with_consumption_source_root_in(
            Some(&context),
            SourceNode::Object(&object),
            crate::BufferedConsumption::Owned,
            false,
            &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("normalized object");
                };
                object.visit_member_occurrences(&mut |_, member| {
                    assert!(
                        member
                            .visit_buffered_source_root(&mut |node| {
                                assert!(matches!(node, SourceNode::Object(_)));
                                descendants.set(descendants.get() + 1);
                                ControlFlow::Break(())
                            })
                            .unwrap()
                            .is_break()
                    );
                    ControlFlow::Break(())
                })
            },
        )
        .unwrap();
        assert!(outcome.is_break());
        assert_eq!(provider.calls.get(), 2);
        assert_eq!(descendants.get(), 1);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[derive(Debug, Default)]
    struct AcquisitionCounts {
        root: Cell<usize>,
        ordinary: Cell<usize>,
        reused: Cell<usize>,
    }

    #[derive(Debug)]
    struct ReusableSource<'a> {
        counts: &'a AcquisitionCounts,
        depth: usize,
    }

    impl crate::SourceValue for ReusableSource<'_> {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            crate::source_object_root(self, visitor)
        }

        fn visit_buffered_source_root(
            &self,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            self.counts.root.set(self.counts.root.get() + 1);
            Ok(crate::source_object_root(self, visitor))
        }
    }

    impl SourceProvider for ReusableSource<'_> {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("acquired descendants must use their buffered representation")
        }

        fn visit_buffered_source_position(
            &self,
            position: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            self.counts.ordinary.set(self.counts.ordinary.get() + 1);
            Err(crate::BufferedAcquisitionError::AcquisitionStopped { position }.into())
        }

        fn visit_acquired_source_position(
            &self,
            acquired: AcquiredSourcePosition<'_>,
            visitor: &mut SourceVisitor<'_>,
        ) -> Option<Result<ControlFlow<()>, BufferedSourceError>> {
            let position = acquired.position_for(self)?;
            assert_eq!(position, SourcePosition::new(self.depth + 1));
            self.counts.reused.set(self.counts.reused.get() + 1);
            if self.depth == 0 {
                let child = ReusableSource {
                    counts: self.counts,
                    depth: 1,
                };
                Some(Ok(crate::source_object_root(&child, visitor)))
            } else {
                Some(Ok(visitor(SourceNode::Number("7"))))
            }
        }
    }

    impl SourceObjectProvider for ReusableSource<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(
                WireText::Utf8("nested"),
                SourcePosition::new(self.depth + 1),
            )
        }
    }

    #[test]
    fn complete_acquisition_covers_a_nested_immutable_descendant() {
        let counts = AcquisitionCounts::default();
        let source = ReusableSource {
            counts: &counts,
            depth: 0,
        };
        let projected = crate::acquire_source(&source, &mut |acquired| {
            let SourceNode::Object(object) = acquired.node() else {
                panic!("acquired root must be an object");
            };
            object.visit_member_occurrences(&mut |_, child| {
                child
                    .visit_buffered_source_root(&mut |node| {
                        let SourceNode::Object(object) = node else {
                            panic!("acquired member must be an object");
                        };
                        object.visit_member_occurrences(&mut |_, grandchild| {
                            grandchild
                                .visit_buffered_source_root(&mut |node| {
                                    assert!(matches!(node, SourceNode::Number("7")));
                                    ControlFlow::Continue(())
                                })
                                .unwrap()
                        })
                    })
                    .unwrap()
            })
        })
        .unwrap();
        assert_eq!(projected, Projection::Completed);
        assert_eq!(counts.root.get(), 1);
        assert_eq!(counts.ordinary.get(), 0);
        assert_eq!(counts.reused.get(), 2);
    }

    #[derive(Debug)]
    struct LateModel;
    impl BufferedSourceModel for LateModel {
        type Error = BufferedSourceError;
        fn visit_buffered_failure_diagnostics(
            source: &mut Self::Error,
            visitor: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            source.visit_diagnostics(visitor)
        }
        fn with_buffered_source(
            _operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: BufferedSource<'_>,
            visitor: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            let provider = LateProvider::default();
            let object = SourceObject::new(&provider);
            assert!(
                object
                    .visit_member_occurrences(&mut |_, value| value
                        .visit_buffered_source_root(&mut |_| ControlFlow::Continue(()))
                        .unwrap())
                    .is_continue()
            );
            buffered_filtered_source_root(None, &object, "kind", false, &mut |node| {
                let SourceNode::Object(filtered) = node else {
                    panic!("filtered object")
                };
                filtered.visit_source_members(&mut |_, value| match project_source(
                    value,
                    &mut |_| visitor(&7_u8),
                ) {
                    Ok(flow) => flow.into(),
                    Err(_) => ControlFlow::Break(()),
                })
            })
            .map(Projection::from)
        }
    }
    #[test]
    fn late_buffered_replay_keeps_original_typed_cause_through_checked_model() {
        let account = crate::source::test_support::LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let mut effects = 0;
        let factory = context
            .reserve(
                1,
                crate::buffered_model_factory_bytes::<LateModel>().unwrap(),
            )
            .unwrap();
        let ControlFlow::Continue(bootstrap) =
            crate::prepare_buffered_model::<LateModel>(&context).unwrap()
        else {
            panic!("unexpected model preparation stop");
        };
        drop(factory);
        let error = project_buffered_model_source::<LateModel>(
            bootstrap,
            BufferedSource::new(SourceNode::Null),
            &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            },
        )
        .unwrap_err();
        assert!(
            matches!(error,ModelProjectionError::Acquisition{source:BufferedSourceError::Acquisition(crate::BufferedAcquisitionError::AcquisitionStopped{position})} if position==SourcePosition::new(1)),
            "original acquisition cause: {error:?}"
        );
        assert_eq!(effects, 0);
        assert_eq!(account.retained(), 0);
    }
    #[test]
    fn buffered_tail_plain_replay_uses_the_original_buffered_provider() {
        let provider = LateProvider::default();
        let sequence = SourceSequence::new(&provider);
        let mut effects = 0;
        let outcome = buffered_sequence_tail_root(None, &sequence, false, &mut |node| {
            let SourceNode::Sequence(tail) = node else {
                panic!("tail")
            };
            tail.visit_source_elements(&mut |value| {
                assert_eq!(
                    project_source(value, &mut |node| {
                        assert!(matches!(node, SourceNode::Number("7")));
                        effects += 1;
                        ControlFlow::Continue(())
                    })
                    .unwrap(),
                    Projection::Completed
                );
                ControlFlow::Continue(())
            })
        })
        .unwrap();
        assert!(outcome.is_continue());
        assert_eq!(effects, 1);
    }

    #[derive(Debug)]
    struct Zero;
    impl crate::WireValue for Zero {
        fn visit_root(&self, _: &mut crate::NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug)]
    struct ProtocolFirst;
    impl crate::SourceValue for ProtocolFirst {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            assert_eq!(
                crate::project(&Zero, &mut |_| panic!("zero producer")),
                Err(crate::ProjectionError::ZeroRoot)
            );
            let original = BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::AcquisitionStopped {
                    position: SourcePosition::new(9),
                },
            );
            assert_eq!(
                original.record_refusal(),
                BufferedSourceError::Protocol(crate::ProjectionError::ZeroRoot)
            );
            visitor(SourceNode::Null)
        }
    }
    #[test]
    fn original_protocol_fault_precedes_later_acquisition_and_blocks_effects() {
        let mut effects = 0;
        assert_eq!(
            project_source(&ProtocolFirst, &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            }),
            Err(crate::ProjectionError::ZeroRoot)
        );
        assert_eq!(effects, 0);
        assert_eq!(
            crate::project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
            Projection::Completed
        );
    }
    #[derive(Debug)]
    struct AcquisitionFirst;
    impl crate::SourceValue for AcquisitionFirst {
        fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            let original = BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::AcquisitionStopped {
                    position: SourcePosition::new(9),
                },
            );
            assert_eq!(original.record_refusal(), original);
            assert_eq!(
                crate::project(&Zero, &mut |_| panic!(
                    "first acquisition blocks later producer"
                )),
                Err(crate::ProjectionError::Acquisition(
                    crate::BufferedAcquisitionError::AcquisitionStopped {
                        position: SourcePosition::new(9)
                    }
                ))
            );
            ControlFlow::Break(())
        }
    }
    #[test]
    fn acquisition_precedes_secondary_stop_and_retains_walkable_leaf() {
        use std::error::Error;
        let mut effects = 0;
        let error = project_source(&AcquisitionFirst, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        })
        .unwrap_err();
        let expected = crate::BufferedAcquisitionError::AcquisitionStopped {
            position: SourcePosition::new(9),
        };
        assert_eq!(error, crate::ProjectionError::Acquisition(expected));
        assert_eq!(
            error
                .source()
                .unwrap()
                .downcast_ref::<crate::BufferedAcquisitionError>(),
            Some(&expected)
        );
        assert_eq!(effects, 0);
    }
    #[derive(Debug)]
    struct ReplayFirst;
    impl crate::SourceValue for ReplayFirst {
        fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            let replay = crate::SourceReplayError::ForeignOwner {
                position: SourcePosition::new(11),
            };
            assert_eq!(
                BufferedSourceError::Replay(replay).record_refusal(),
                BufferedSourceError::Replay(replay)
            );
            ControlFlow::Break(())
        }
    }
    #[test]
    fn original_replay_fault_keeps_its_identity_in_common_transport() {
        let error = project_source(&ReplayFirst, &mut |_| panic!("no replay effect")).unwrap_err();
        assert_eq!(
            error,
            crate::ProjectionError::Replay(crate::SourceReplayError::ForeignOwner {
                position: SourcePosition::new(11)
            })
        );
    }
}
