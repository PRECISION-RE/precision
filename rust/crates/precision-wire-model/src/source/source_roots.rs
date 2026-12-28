use crate::traversal::protocol_slot::ProtocolSlot;
use crate::{ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, projection_checkpoint};
use std::ops::ControlFlow;

use super::{
    SourceNode, SourceObject, SourceObjectProvider, SourceSequence, SourceSequenceProvider,
    SourceVisitor,
};

/// Delivers an opaque object scope without exposing its raw provider.
pub fn source_object_root(
    provider: &dyn SourceObjectProvider,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    let scope = SourceObject::new(provider);
    visitor(SourceNode::Object(&scope))
}

/// Delivers an opaque sequence scope without exposing its raw provider.
pub fn source_sequence_root(
    provider: &dyn SourceSequenceProvider,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    let scope = SourceSequence::new(provider);
    visitor(SourceNode::Sequence(&scope))
}

pub(in crate::source) fn source_object_root_with_context(
    context: Option<&SourceContext<'_>>,
    provider: &dyn SourceObjectProvider,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, ProjectionError> {
    match context {
        Some(context) => admitted_object_root(context, provider, visitor),
        None => Ok(source_object_root(provider, visitor)),
    }
}

fn admitted_object_root(
    context: &SourceContext<'_>,
    provider: &dyn SourceObjectProvider,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, ProjectionError> {
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _root_scope = crate::traversal::root_scope::RootScope::enter();
    let ControlFlow::Continue((setup, visitor_frame)) =
        admit_root_frame(context, SourceObject::new)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(handoff) =
        crate::traversal::protocol_slot_transfer::admit_handoff::<SourceObject<'_>>(context)
            .map_err(|located| located.cause)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(mut scope) =
        ProtocolSlot::new_checked_in_from_state_transfer(context, 0, provider, SourceObject::new)
            .map_err(|located| located.cause)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let constructed = scope.finish_construction().map_err(|located| located.cause);
    if !matches!(constructed, Ok(ControlFlow::Continue(()))) {
        drop(scope.resident);
        drop(handoff);
        drop(setup);
        drop(visitor_frame);
        drop(scope.scope);
        return constructed;
    }
    drop(handoff);
    drop(setup);
    let outcome = projection_checkpoint().map(|flow| match flow {
        ControlFlow::Continue(()) => visitor(SourceNode::Object(&scope.resident.slot.value)),
        ControlFlow::Break(()) => ControlFlow::Break(()),
    });
    drop(scope.resident);
    drop(visitor_frame);
    let checkpoint = projection_checkpoint();
    drop(scope.scope);
    let outcome = outcome?;
    match checkpoint? {
        ControlFlow::Continue(()) => Ok(outcome),
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
    }
}

pub(in crate::source) fn source_sequence_root_with_context(
    context: Option<&SourceContext<'_>>,
    provider: &dyn SourceSequenceProvider,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, ProjectionError> {
    match context {
        Some(context) => admitted_sequence_root(context, provider, visitor),
        None => Ok(source_sequence_root(provider, visitor)),
    }
}

fn admitted_sequence_root(
    context: &SourceContext<'_>,
    provider: &dyn SourceSequenceProvider,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, ProjectionError> {
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _root_scope = crate::traversal::root_scope::RootScope::enter();
    let ControlFlow::Continue((setup, visitor_frame)) =
        admit_root_frame(context, SourceSequence::new)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(handoff) =
        crate::traversal::protocol_slot_transfer::admit_handoff::<SourceSequence<'_>>(context)
            .map_err(|located| located.cause)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(mut scope) =
        ProtocolSlot::new_checked_in_from_state_transfer(context, 0, provider, SourceSequence::new)
            .map_err(|located| located.cause)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let constructed = scope.finish_construction().map_err(|located| located.cause);
    if !matches!(constructed, Ok(ControlFlow::Continue(()))) {
        drop(scope.resident);
        drop(handoff);
        drop(setup);
        drop(visitor_frame);
        drop(scope.scope);
        return constructed;
    }
    drop(handoff);
    drop(setup);
    let outcome = projection_checkpoint().map(|flow| match flow {
        ControlFlow::Continue(()) => visitor(SourceNode::Sequence(&scope.resident.slot.value)),
        ControlFlow::Break(()) => ControlFlow::Break(()),
    });
    drop(scope.resident);
    drop(visitor_frame);
    let checkpoint = projection_checkpoint();
    drop(scope.scope);
    let outcome = outcome?;
    match checkpoint? {
        ControlFlow::Continue(()) => Ok(outcome),
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
    }
}

fn admit_root_frame<'account, State, Scope, Constructor>(
    context: &SourceContext<'account>,
    constructor: Constructor,
) -> Result<ControlFlow<(), (ScratchGrant<'account>, ScratchGrant<'account>)>, ProjectionError>
where
    Constructor: FnOnce(State) -> Scope,
{
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes =
        root_setup_bytes(constructor).map_err(crate::traversal::root_scope::record_fault)?;
    let setup = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let setup = setup?;
    let visitor_bytes = root_visitor_bytes().map_err(crate::traversal::root_scope::record_fault)?;
    let visitor = context
        .reserve(1, visitor_bytes)
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue((setup, visitor?)))
}

fn root_setup_bytes<State, Scope, Constructor>(_: Constructor) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce(State) -> Scope,
{
    type Grant<'account> = ScratchGrant<'account>;
    crate::checked_workspace_size(
        0,
        &[
            size_of::<State>(),
            size_of::<Constructor>(),
            size_of::<fn(State) -> Scope>(),
            size_of::<Result<ControlFlow<(), (Grant<'_>, Grant<'_>)>, ProjectionError>>(),
            size_of::<Result<ControlFlow<(), (Grant<'_>, Grant<'_>)>, ProjectionError>>(),
            size_of::<
                Result<ControlFlow<(), ScratchGrant<'_>>, crate::traversal::root_scope::Located>,
            >(),
            size_of::<
                Result<ControlFlow<(), ScratchGrant<'_>>, crate::traversal::root_scope::Located>,
            >(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'_>>, ProjectionError>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'_>, crate::traversal::root_scope::Located>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<usize>(),
            size_of::<usize>(),
        ],
    )
}

fn root_visitor_bytes() -> Result<u64, ProjectionError> {
    crate::checked_workspace_size(
        0,
        &[
            size_of::<SourceNode<'_>>(),
            size_of::<SourceNode<'_>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            size_of::<Result<ControlFlow<()>, ProjectionError>>(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::{NestedProvider, StoppingScratchAccount};

    #[test]
    fn root_constructor_items_have_no_retained_environment() {
        fn verify<State, Scope, Constructor>(_: Constructor)
        where
            Constructor: FnOnce(State) -> Scope,
        {
            assert_eq!(size_of::<Constructor>(), 0);
            assert!(!std::mem::needs_drop::<Constructor>());
        }

        verify(SourceObject::new);
        verify(SourceSequence::new);
    }

    #[test]
    fn source_root_stops_when_the_resident_scope_release_captures_failure() {
        use crate::{ReleaseToken, ScratchAccount, TypedFailureBoundaryError};
        use std::cell::Cell;

        #[derive(Debug)]
        struct ReleaseStop<'scope> {
            capture: &'scope crate::TypedFailureCapture,
            armed: Cell<bool>,
            attempted: Cell<bool>,
        }
        impl ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    assert_eq!(self.capture.capture(), Ok(true));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        for sequence in [false, true] {
            let result = crate::with_typed_failure_scope(|capture| {
                let account = ReleaseStop {
                    capture,
                    armed: Cell::new(false),
                    attempted: Cell::new(false),
                };
                let context = SourceContext::charged(&account);
                let provider = NestedProvider::default();
                let mut visitor = |_: SourceNode<'_>| {
                    account.armed.set(true);
                    ControlFlow::Continue(())
                };
                let flow = if sequence {
                    source_sequence_root_with_context(Some(&context), &provider, &mut visitor)
                } else {
                    source_object_root_with_context(Some(&context), &provider, &mut visitor)
                };
                assert!(matches!(flow, Ok(ControlFlow::Break(()))));
                assert!(account.attempted.get());
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(result, Err(TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn source_root_admission_preserves_an_earlier_typed_stop() {
        for refused in [false, true] {
            for sequence in [false, true] {
                let outcome = crate::with_typed_failure_scope(|capture| {
                    let account = StoppingScratchAccount::new(capture, refused);
                    let context = SourceContext::charged(&account);
                    let sibling = context.reserve(1, 1).unwrap();
                    let provider = NestedProvider::default();
                    account.arm();
                    let flow = if sequence {
                        source_sequence_root_with_context(Some(&context), &provider, &mut |_| {
                            panic!("stopped sequence root")
                        })
                    } else {
                        source_object_root_with_context(Some(&context), &provider, &mut |_| {
                            panic!("stopped object root")
                        })
                    }
                    .unwrap();
                    assert!(flow.is_break());
                    assert_eq!(account.retained(), 1);
                    drop(sibling);
                    assert_eq!(account.retained(), 0);
                    Err::<(), _>(std::io::Error::other("original root stop"))
                });
                assert!(
                    matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original root stop")
                );
            }
        }
    }

    #[test]
    fn source_root_preserves_a_stop_captured_by_its_consumer() {
        for sequence in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = StoppingScratchAccount::new(capture, false);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                let provider = NestedProvider::default();
                let mut consume = |_: SourceNode<'_>| {
                    assert!(account.retained() > 1);
                    assert_eq!(capture.capture(), Ok(true));
                    ControlFlow::Continue(())
                };
                let flow = if sequence {
                    source_sequence_root_with_context(Some(&context), &provider, &mut consume)
                } else {
                    source_object_root_with_context(Some(&context), &provider, &mut consume)
                }
                .unwrap();
                assert!(flow.is_break());
                assert_eq!(account.retained(), 1);
                drop(sibling);
                assert_eq!(account.retained(), 0);
                Err::<(), _>(std::io::Error::other("original consumer stop"))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original consumer stop")
            );
        }
    }
}
