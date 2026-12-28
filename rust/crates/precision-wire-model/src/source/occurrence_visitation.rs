use std::{error::Error, ops::ControlFlow};

use super::{SourceObject, SourceOccurrence, SourceSequence};
use crate::traversal::visitation_protocol::visitation_protocol_with_context;
use crate::{Projection, ProjectionVisitError, SourceContext, WireText};

mod declared_members;
mod element_position;
mod element_preparation;
mod element_producer;
mod local_delivery;
mod member_position;
mod member_preparation;
mod member_producer;
mod preparation;
pub use declared_members::{DeclaredSourceMember, visit_declared_members};
pub use element_preparation::IndexedElementPreparation;
pub use member_preparation::IndexedMemberPreparation;

fn admit_indexed_invocation_raw<'account>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    bytes: usize,
) -> Result<ControlFlow<(), crate::ScratchGrant<'account>>, crate::ProjectionError> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let admission = context.reserve(1, u64::try_from(bytes).unwrap_or(u64::MAX));
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match admission {
        Ok(grant) => Ok(ControlFlow::Continue(grant)),
        Err(source) => match capture.capture() {
            Ok(true) => Err(source.into()),
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(source) => Err(source),
        },
    }
}

fn admit_indexed_invocation<'account, E: Error + 'static>(
    context: &SourceContext<'account>,
    capture: &crate::TypedFailureCapture,
    bytes: usize,
) -> Result<ControlFlow<(), crate::ScratchGrant<'account>>, crate::ObjectModelError<E>> {
    admit_indexed_invocation_raw(context, capture, bytes).map_err(|source| {
        crate::ObjectModelError::Members(crate::CollectionSourceError::Producer(source))
    })
}

fn indexed_invocation_checkpoint<E: Error + 'static>()
-> Result<ControlFlow<()>, crate::ObjectModelError<E>> {
    crate::projection_checkpoint().map_err(|source| {
        crate::ObjectModelError::Members(crate::CollectionSourceError::Producer(source))
    })
}

fn indexed_invocation_bytes<State, Domain: Error + 'static>() -> usize {
    use crate::{
        CollectionSourceError, ObjectModelError, ProjectionError, ScratchGrant, ScratchRefusal,
    };

    type Receipt<'account> = Result<ScratchGrant<'account>, ScratchRefusal>;
    type Checkpoint = Result<ControlFlow<()>, ProjectionError>;
    let awaiting = size_of::<(Receipt<'_>, Checkpoint)>()
        .max(size_of::<(ScratchRefusal, Result<bool, ProjectionError>)>())
        .max(size_of::<
            Result<ControlFlow<(), ScratchGrant<'_>>, ObjectModelError<Domain>>,
        >())
        .saturating_add(size_of::<(
            &SourceContext<'_>,
            &crate::TypedFailureCapture,
            usize,
        )>());
    let visiting = size_of::<State>()
        .saturating_add(size_of::<usize>())
        .saturating_add(crate::traversal::visitation_protocol::visitation_entry_bytes::<Domain>());
    // A completed visitation moves through its indexed and object error
    // wrappers. Its producer and delivery state retire before that transfer.
    let completing = size_of::<Result<Projection, ProjectionVisitError<Domain>>>()
        .max(size_of::<Result<Projection, CollectionSourceError<Domain>>>())
        .max(size_of::<Result<Projection, ObjectModelError<Domain>>>());
    let resumed = size_of::<super::indexed_source_visitation::IndexedSourceVisitation>()
        .saturating_add(size_of::<ScratchGrant<'_>>())
        .saturating_add(visiting.max(completing));
    awaiting.max(resumed)
}

/// Visits indexed members using an enclosing validation state and failure owner.
///
/// The enclosing operation admits the invocation arguments and returned model result.
///
/// # Errors
/// Original workspace, indexed member or traversal failure.
fn visit_source_member_identities_with_state_in<'source, State, E: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &crate::TypedFailureCapture,
    object: &'source SourceObject<'source>,
    state: &mut State,
    visitor: for<'text> fn(
        &mut State,
        WireText<'text>,
        SourceOccurrence<'source>,
    ) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, crate::ObjectModelError<E>> {
    if indexed_invocation_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes =
        indexed_invocation_bytes::<member_producer::MemberProducer<'_, 'source, State, E>, E>();
    let ControlFlow::Continue(_invocation) =
        admit_indexed_invocation::<E>(context, capture, bytes)?
    else {
        return Ok(Projection::Stopped);
    };
    let indexed = super::indexed_source_visitation::IndexedSourceVisitation::default();
    let producer = member_producer::MemberProducer {
        object,
        indexed: &indexed,
        state,
        visitor,
    };
    let position_bytes = member_producer::position_entry_bytes::<State, E>();
    let outcome =
        crate::traversal::visitation_protocol::visitation_protocol_from_state_with_context(
            context,
            capture,
            position_bytes,
            producer,
            member_producer::visit::<State, E>,
        );
    indexed
        .finish(outcome)
        .map_err(crate::ObjectModelError::Members)
}

/// Visits indexed elements using an enclosing validation state and failure owner.
///
/// The enclosing operation admits the invocation arguments and returned model result.
///
/// # Errors
/// Original workspace, indexed element or traversal failure.
fn visit_source_element_identities_with_state_in<'source, State, E: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &crate::TypedFailureCapture,
    sequence: &'source SourceSequence<'source>,
    state: &mut State,
    visitor: fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, crate::ObjectModelError<E>> {
    if indexed_invocation_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes =
        indexed_invocation_bytes::<element_producer::ElementProducer<'_, 'source, State, E>, E>();
    let ControlFlow::Continue(_invocation) =
        admit_indexed_invocation::<E>(context, capture, bytes)?
    else {
        return Ok(Projection::Stopped);
    };
    let indexed = super::indexed_source_visitation::IndexedSourceVisitation::default();
    let producer = element_producer::ElementProducer {
        sequence,
        indexed: &indexed,
        state,
        visitor,
    };
    let position_bytes = element_producer::position_entry_bytes::<State, E>();
    let outcome =
        crate::traversal::visitation_protocol::visitation_protocol_from_state_with_context(
            context,
            capture,
            position_bytes,
            producer,
            element_producer::visit::<State, E>,
        );
    indexed
        .finish(outcome)
        .map_err(crate::ObjectModelError::Members)
}

/// Visits scoped member identities before any child value projection.
///
/// Occurrence authority cannot escape the enclosing object callback.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{SourceObjectProvider, SourceNode, source_object_root, try_visit_source_members};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(provider: &dyn SourceObjectProvider) {
///     let mut retained = None;
///     let _ = source_object_root(provider, &mut |node| {
///         let SourceNode::Object(object) = node else { return ControlFlow::Break(()); };
///         let _ = try_visit_source_members(object, &mut |_, occurrence| {
///             retained = Some(occurrence);
///             Ok::<_, Infallible>(ControlFlow::Continue(()))
///         });
///         ControlFlow::Continue(())
///     });
///     assert!(retained.is_none());
/// }
/// ```
///
/// # Errors
/// Original consumer failure or producer protocol refusal.
pub fn try_visit_source_members<'source, E: Error + 'static>(
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(WireText<'_>, SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    source_members_operation(None, object, visitor)
}

pub(in crate::source) fn source_members_operation<'source, E: Error + 'static>(
    context: Option<&SourceContext<'_>>,
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(WireText<'_>, SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visitation_protocol_with_context(context, |deliver| {
        object.visit_member_occurrences(&mut |name, occurrence| {
            deliver(&mut || visitor(name, occurrence))
        })
    })
}

/// Visits scoped element identities before any child value projection.
///
/// Occurrence authority cannot escape the enclosing sequence callback.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{SourceSequenceProvider, SourceNode, source_sequence_root, try_visit_source_elements};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(provider: &dyn SourceSequenceProvider) {
///     let mut retained = None;
///     let _ = source_sequence_root(provider, &mut |node| {
///         let SourceNode::Sequence(sequence) = node else { return ControlFlow::Break(()); };
///         let _ = try_visit_source_elements(sequence, &mut |occurrence| {
///             retained = Some(occurrence);
///             Ok::<_, Infallible>(ControlFlow::Continue(()))
///         });
///         ControlFlow::Continue(())
///     });
///     assert!(retained.is_none());
/// }
/// ```
///
/// # Errors
/// Original consumer failure or producer protocol refusal.
pub fn try_visit_source_elements<'source, E: Error + 'static>(
    sequence: &'source SourceSequence<'source>,
    visitor: &mut impl FnMut(SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    source_elements_operation(None, sequence, visitor)
}

pub(in crate::source) fn source_elements_operation<'source, E: Error + 'static>(
    context: Option<&SourceContext<'_>>,
    sequence: &'source SourceSequence<'source>,
    visitor: &mut impl FnMut(SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visitation_protocol_with_context(context, |deliver| {
        sequence.visit_element_occurrences(&mut |occurrence| deliver(&mut || visitor(occurrence)))
    })
}

/// Visits member identities before child projection while retaining input-indexed failures.
///
/// # Errors
/// Original indexed member cause, child protocol refusal or enclosing traversal failure.
pub fn visit_source_member_identities<'source, E: Error + 'static>(
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(WireText<'_>, SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, crate::CollectionSourceError<E>> {
    indexed_source_members(object, visitor)
}

fn indexed_source_members<'source, E: Error + 'static>(
    object: &'source SourceObject<'source>,
    visitor: &mut impl FnMut(WireText<'_>, SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, crate::CollectionSourceError<E>> {
    if crate::projection_checkpoint()
        .map_err(crate::CollectionSourceError::Producer)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let state = super::indexed_source_visitation::IndexedSourceVisitation::default();
    let outcome = source_members_operation(None, object, &mut |name, occurrence| {
        state.visit(|| visitor(name, occurrence))
    });
    state.finish(outcome)
}

/// Visits element identities before child projection while retaining input-indexed failures.
///
/// # Errors
/// Original indexed element cause, child protocol refusal or enclosing traversal failure.
pub fn visit_source_element_identities<'source, E: Error + 'static>(
    sequence: &'source SourceSequence<'source>,
    visitor: &mut impl FnMut(SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, crate::CollectionSourceError<E>> {
    indexed_source_elements(sequence, visitor)
}

fn indexed_source_elements<'source, E: Error + 'static>(
    sequence: &'source SourceSequence<'source>,
    visitor: &mut impl FnMut(SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, crate::CollectionSourceError<E>> {
    if crate::projection_checkpoint()
        .map_err(crate::CollectionSourceError::Producer)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let state = super::indexed_source_visitation::IndexedSourceVisitation::default();
    let outcome = source_elements_operation(None, sequence, &mut |occurrence| {
        state.visit(|| visitor(occurrence))
    });
    state.finish(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::{LimitedScratchAccount, NestedProvider};
    use std::{cell::Cell, convert::Infallible};

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn count_member(
        count: &mut usize,
        _: WireText<'_>,
        _: SourceOccurrence<'_>,
    ) -> Result<ControlFlow<()>, Infallible> {
        *count += 1;
        Ok(ControlFlow::Continue(()))
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn count_element(
        count: &mut usize,
        _: SourceOccurrence<'_>,
    ) -> Result<ControlFlow<()>, Infallible> {
        *count += 1;
        Ok(ControlFlow::Continue(()))
    }

    struct PreparedCount<'a> {
        count: &'a Cell<usize>,
        failed: &'a Cell<bool>,
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn count_prepared_member(
        state: &mut PreparedCount<'_>,
        _: WireText<'_>,
        _: SourceOccurrence<'_>,
    ) -> Result<ControlFlow<()>, Infallible> {
        state.count.set(state.count.get() + 1);
        Ok(ControlFlow::Continue(()))
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn count_prepared_element(
        state: &mut PreparedCount<'_>,
        _: SourceOccurrence<'_>,
    ) -> Result<ControlFlow<()>, Infallible> {
        state.count.set(state.count.get() + 1);
        Ok(ControlFlow::Continue(()))
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn finish_prepared(
        _: &mut PreparedCount<'_>,
    ) -> Result<Projection, crate::ObjectModelError<Infallible>> {
        Ok(Projection::Completed)
    }

    fn store_prepared_failure(
        state: &mut PreparedCount<'_>,
        _: crate::ObjectModelError<Infallible>,
    ) {
        state.failed.set(true);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn public_preparation_precedes_state_and_provider_effects() {
        for limit in [1, u64::MAX] {
            for sequence in [false, true] {
                let account = LimitedScratchAccount::new(limit);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                let provider = NestedProvider::default();
                let constructed = Cell::new(false);
                let count = Cell::new(0);
                let failed = Cell::new(false);
                let boundary = crate::with_typed_failure_scope(|capture| {
                    let mut outcome = None;
                    if sequence {
                        let _ = crate::source_sequence_root(&provider, &mut |node| {
                            let crate::SourceNode::Sequence(value) = node else {
                                panic!("sequence root")
                            };
                            let prepared =
                                IndexedElementPreparation::<PreparedCount<'_>, Infallible>::new(
                                    &context, capture,
                                );
                            outcome = Some(match prepared {
                                Ok(ControlFlow::Continue(preparation)) => {
                                    constructed.set(true);
                                    let state = PreparedCount {
                                        count: &count,
                                        failed: &failed,
                                    };
                                    let projected = preparation
                                        .visit(
                                            value,
                                            state,
                                            count_prepared_element,
                                            finish_prepared,
                                            store_prepared_failure,
                                        )
                                        .unwrap();
                                    assert_eq!(projected, Projection::Completed);
                                    assert_eq!(count.get(), 1);
                                    assert!(!failed.get());
                                    Ok(projected)
                                }
                                Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
                                Err(source) => Err(source),
                            });
                            if outcome.as_ref().is_some_and(Result::is_err) {
                                ControlFlow::Break(())
                            } else {
                                ControlFlow::Continue(())
                            }
                        });
                    } else {
                        let _ = crate::source_object_root(&provider, &mut |node| {
                            let crate::SourceNode::Object(value) = node else {
                                panic!("object root")
                            };
                            let prepared =
                                IndexedMemberPreparation::<PreparedCount<'_>, Infallible>::new(
                                    &context, capture,
                                );
                            outcome = Some(match prepared {
                                Ok(ControlFlow::Continue(preparation)) => {
                                    constructed.set(true);
                                    let state = PreparedCount {
                                        count: &count,
                                        failed: &failed,
                                    };
                                    let projected = preparation
                                        .visit(
                                            value,
                                            state,
                                            count_prepared_member,
                                            finish_prepared,
                                            store_prepared_failure,
                                        )
                                        .unwrap();
                                    assert_eq!(projected, Projection::Completed);
                                    assert_eq!(count.get(), 1);
                                    assert!(!failed.get());
                                    Ok(projected)
                                }
                                Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
                                Err(source) => Err(source),
                            });
                            if outcome.as_ref().is_some_and(Result::is_err) {
                                ControlFlow::Break(())
                            } else {
                                ControlFlow::Continue(())
                            }
                        });
                    }
                    outcome.unwrap().map(|_| ())
                });
                if limit == 1 {
                    assert!(matches!(
                        boundary,
                        Err(crate::TypedFailureBoundaryError::Operation(
                            crate::ObjectModelError::Members(
                                crate::CollectionSourceError::Producer(
                                    crate::ProjectionError::Scratch(_)
                                )
                            )
                        ))
                    ));
                    assert!(!constructed.get());
                    assert_eq!(provider.calls.get(), 0);
                } else {
                    assert!(boundary.is_ok());
                    assert!(constructed.get());
                }
                assert_eq!(account.retained(), 1);
                drop(sibling);
                assert_eq!(account.retained(), 0);
            }
        }
    }

    #[test]
    fn preparation_release_stop_precedes_the_caller_result() {
        #[derive(Debug)]
        struct ReleaseStop<'a> {
            capture: &'a crate::TypedFailureCapture,
            armed: &'a Cell<bool>,
            observed: &'a Cell<bool>,
        }
        impl crate::ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    assert_eq!(self.capture.capture(), Ok(true));
                    self.observed.set(true);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        struct State<'a> {
            armed: &'a Cell<bool>,
            visited: &'a Cell<usize>,
        }
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn visit(
            state: &mut State<'_>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            state.visited.set(state.visited.get() + 1);
            Ok(ControlFlow::Continue(()))
        }
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn finish(
            state: &mut State<'_>,
        ) -> Result<Projection, crate::ObjectModelError<Infallible>> {
            state.armed.set(true);
            Ok(Projection::Completed)
        }
        fn failure(_: &mut State<'_>, _: crate::ObjectModelError<Infallible>) {
            panic!("unexpected failure");
        }

        let armed = Cell::new(false);
        let observed = Cell::new(false);
        let visited = Cell::new(0);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop {
                capture,
                armed: &armed,
                observed: &observed,
            };
            let context = SourceContext::charged(&account);
            let provider = NestedProvider::default();
            let _ = crate::source_object_root(&provider, &mut |node| {
                let crate::SourceNode::Object(value) = node else {
                    panic!("object root")
                };
                let ControlFlow::Continue(preparation) =
                    IndexedMemberPreparation::<State<'_>, Infallible>::new(&context, capture)
                        .unwrap()
                else {
                    panic!("unexpected stop")
                };
                let state = State {
                    armed: &armed,
                    visited: &visited,
                };
                assert!(matches!(
                    preparation.visit(value, state, visit, finish, failure),
                    Ok(Projection::Stopped)
                ));
                ControlFlow::Break(())
            });
            assert!(observed.get());
            assert_eq!(visited.get(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn assert_construction_release_stop(sequence: bool) {
        #[derive(Debug)]
        struct ReleaseStop<'a> {
            capture: &'a crate::TypedFailureCapture,
            armed: &'a Cell<bool>,
            attempted: &'a Cell<bool>,
        }
        impl crate::ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    assert_eq!(self.capture.capture(), Ok(true));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        #[derive(Debug)]
        struct Provider<'a> {
            armed: &'a Cell<bool>,
            positions: &'a Cell<usize>,
        }
        impl crate::SourceProvider for Provider<'_> {
            fn visit_source_position(
                &self,
                _: crate::SourcePosition,
                _: &mut crate::SourceVisitor<'_>,
            ) -> ControlFlow<()> {
                panic!("the stopped member must not project its value")
            }
        }
        impl crate::SourceObjectProvider for Provider<'_> {
            fn visit_member_positions(
                &self,
                visitor: &mut dyn FnMut(WireText<'_>, crate::SourcePosition) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                self.positions.set(self.positions.get() + 1);
                self.armed.set(true);
                visitor(WireText::Utf8("field"), crate::SourcePosition::new(0))
            }
        }
        impl crate::SourceSequenceProvider for Provider<'_> {
            fn visit_element_positions(
                &self,
                visitor: &mut dyn FnMut(crate::SourcePosition) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                self.positions.set(self.positions.get() + 1);
                self.armed.set(true);
                visitor(crate::SourcePosition::new(0))
            }
        }
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn visit(
            state: &mut &Cell<usize>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            state.set(state.get() + 1);
            Ok(ControlFlow::Continue(()))
        }
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn visit_element(
            state: &mut &Cell<usize>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            state.set(state.get() + 1);
            Ok(ControlFlow::Continue(()))
        }
        fn finish(_: &mut &Cell<usize>) -> Result<Projection, crate::ObjectModelError<Infallible>> {
            panic!("completion must not run after the release stop")
        }
        fn failure(_: &mut &Cell<usize>, _: crate::ObjectModelError<Infallible>) {
            panic!("a neutral stop must not create a failure")
        }

        let armed = Cell::new(false);
        let attempted = Cell::new(false);
        let visited = Cell::new(0);
        let positions = Cell::new(0);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop {
                capture,
                armed: &armed,
                attempted: &attempted,
            };
            let context = SourceContext::charged(&account);
            let provider = Provider {
                armed: &armed,
                positions: &positions,
            };
            if sequence {
                let _ = crate::source_sequence_root(&provider, &mut |node| {
                    let crate::SourceNode::Sequence(value) = node else {
                        panic!("sequence root")
                    };
                    let bootstrap_bytes = size_of::<
                        Result<
                            ControlFlow<
                                (),
                                IndexedElementPreparation<'_, '_, '_, &Cell<usize>, Infallible>,
                            >,
                            crate::ObjectModelError<Infallible>,
                        >,
                    >() + size_of::<
                        Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>,
                    >() + size_of::<crate::ScratchGrant<'_>>()
                        + size_of::<&SourceContext<'_>>()
                        + size_of::<&crate::TypedFailureCapture>()
                        + size_of::<usize>();
                    let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
                    let ControlFlow::Continue(preparation) =
                        IndexedElementPreparation::<&Cell<usize>, Infallible>::new(
                            &context, capture,
                        )
                        .unwrap()
                    else {
                        panic!("unexpected preparation stop")
                    };
                    assert!(matches!(
                        preparation.visit(value, &visited, visit_element, finish, failure),
                        Ok(Projection::Stopped)
                    ));
                    drop(bootstrap);
                    ControlFlow::Break(())
                });
            } else {
                let _ = crate::source_object_root(&provider, &mut |node| {
                    let crate::SourceNode::Object(object) = node else {
                        panic!("object root")
                    };
                    let bootstrap_bytes = size_of::<
                        Result<
                            ControlFlow<
                                (),
                                IndexedMemberPreparation<'_, '_, '_, &Cell<usize>, Infallible>,
                            >,
                            crate::ObjectModelError<Infallible>,
                        >,
                    >() + size_of::<
                        Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>,
                    >() + size_of::<crate::ScratchGrant<'_>>()
                        + size_of::<&SourceContext<'_>>()
                        + size_of::<&crate::TypedFailureCapture>()
                        + size_of::<usize>();
                    let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
                    let ControlFlow::Continue(preparation) =
                        IndexedMemberPreparation::<&Cell<usize>, Infallible>::new(
                            &context, capture,
                        )
                        .unwrap()
                    else {
                        panic!("unexpected preparation stop")
                    };
                    assert!(matches!(
                        preparation.visit(object, &visited, visit, finish, failure),
                        Ok(Projection::Stopped)
                    ));
                    drop(bootstrap);
                    ControlFlow::Break(())
                });
            }
            assert!(attempted.get());
            assert_eq!(visited.get(), 0);
            assert_eq!(positions.get(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn event_construction_release_stop_precedes_the_member_callback() {
        assert_construction_release_stop(false);
    }

    #[test]
    fn event_construction_release_stop_precedes_the_element_callback() {
        assert_construction_release_stop(true);
    }

    #[test]
    fn position_bootstrap_release_stop_precedes_the_member_provider() {
        assert_position_bootstrap_release_stop(false);
    }

    #[test]
    fn position_bootstrap_release_stop_precedes_the_element_provider() {
        assert_position_bootstrap_release_stop(true);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn assert_position_bootstrap_release_stop(sequence: bool) {
        use crate::source::indexed_source_visitation::IndexedSourceVisitation;
        use crate::traversal::visitation_protocol::{
            VisitationDelivery, visitation_entry_bytes, visitation_protocol_from_state_with_context,
        };

        #[derive(Debug)]
        struct ReleaseStop<'a> {
            capture: &'a crate::TypedFailureCapture,
            armed: &'a Cell<bool>,
            released: &'a Cell<Option<bool>>,
            refused: &'a Cell<bool>,
            callback_bytes: u64,
        }
        impl crate::ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                _: u64,
                bytes: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                if self.armed.get() && bytes == self.callback_bytes {
                    self.refused.set(true);
                    return Err(crate::ScratchRefusal);
                }
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.released.set(self.capture.capture().ok());
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        #[derive(Debug)]
        struct Provider;
        impl crate::SourceProvider for Provider {
            fn visit_source_position(
                &self,
                _: crate::SourcePosition,
                _: &mut crate::SourceVisitor<'_>,
            ) -> ControlFlow<()> {
                panic!("stopped source value")
            }
        }
        impl crate::SourceObjectProvider for Provider {
            fn visit_member_positions(
                &self,
                _: &mut dyn FnMut(WireText<'_>, crate::SourcePosition) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                panic!("stopped member provider")
            }
        }
        impl crate::SourceSequenceProvider for Provider {
            fn visit_element_positions(
                &self,
                _: &mut dyn FnMut(crate::SourcePosition) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                panic!("stopped element provider")
            }
        }
        fn visit_member(
            _: &mut &Cell<usize>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            panic!("stopped member callback")
        }
        fn visit_element(
            _: &mut &Cell<usize>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            panic!("stopped element callback")
        }
        fn arm_member<'call, 'source: 'call, 'account: 'call>(
            (producer, armed): (
                member_producer::MemberProducer<'call, 'source, &'call Cell<usize>, Infallible>,
                &'call Cell<bool>,
            ),
            delivery: &VisitationDelivery<'_, 'account, Infallible>,
            bootstrap: crate::ScopedSourceScratchReceipt<'account>,
        ) -> ControlFlow<()> {
            armed.set(true);
            member_producer::visit(producer, delivery, bootstrap)
        }
        fn arm_element<'call, 'source: 'call, 'account: 'call>(
            (producer, armed): (
                element_producer::ElementProducer<'call, 'source, &'call Cell<usize>, Infallible>,
                &'call Cell<bool>,
            ),
            delivery: &VisitationDelivery<'_, 'account, Infallible>,
            bootstrap: crate::ScopedSourceScratchReceipt<'account>,
        ) -> ControlFlow<()> {
            armed.set(true);
            element_producer::visit(producer, delivery, bootstrap)
        }
        fn caller_bytes<'account, State>(
            _: fn(
                State,
                &VisitationDelivery<'_, 'account, Infallible>,
                crate::ScopedSourceScratchReceipt<'account>,
            ) -> ControlFlow<()>,
        ) -> usize {
            size_of::<State>()
                + size_of::<Result<Projection, ProjectionVisitError<Infallible>>>()
                + size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>()
                + size_of::<crate::ScratchGrant<'_>>()
                + visitation_entry_bytes::<Infallible>()
        }

        fn callback_bytes<Position, Callback>(_: impl FnOnce(Position) -> Callback) -> u64 {
            (size_of::<Callback>() + size_of::<crate::ScratchGrant<'_>>()) as u64
        }
        let callback_bytes = if sequence {
            callback_bytes(element_position::element_position::<&Cell<usize>, Infallible>)
        } else {
            callback_bytes(member_position::member_position::<&Cell<usize>, Infallible>)
        };
        let released = Cell::new(None);
        let refused = Cell::new(false);
        let armed = Cell::new(false);
        let visited = Cell::new(0);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop {
                capture,
                armed: &armed,
                released: &released,
                refused: &refused,
                callback_bytes,
            };
            let context = SourceContext::charged(&account);
            let provider = Provider;
            let indexed = IndexedSourceVisitation::default();
            let mut state = &visited;
            if sequence {
                let guard = context
                    .reserve(1, caller_bytes(arm_element) as u64)
                    .unwrap();
                let scope = SourceSequence::new(&provider);
                let producer = element_producer::ElementProducer {
                    sequence: &scope,
                    indexed: &indexed,
                    state: &mut state,
                    visitor: visit_element,
                };
                let result = visitation_protocol_from_state_with_context(
                    &context,
                    capture,
                    element_producer::position_entry_bytes::<&Cell<usize>, Infallible>(),
                    (producer, &armed),
                    arm_element,
                );
                assert!(matches!(result, Ok(Projection::Stopped)));
                drop(guard);
            } else {
                let guard = context.reserve(1, caller_bytes(arm_member) as u64).unwrap();
                let scope = SourceObject::new(&provider);
                let producer = member_producer::MemberProducer {
                    object: &scope,
                    indexed: &indexed,
                    state: &mut state,
                    visitor: visit_member,
                };
                let result = visitation_protocol_from_state_with_context(
                    &context,
                    capture,
                    member_producer::position_entry_bytes::<&Cell<usize>, Infallible>(),
                    (producer, &armed),
                    arm_member,
                );
                assert!(matches!(result, Ok(Projection::Stopped)));
                drop(guard);
            }
            assert_eq!(released.get(), Some(true));
            assert!(!refused.get());
            assert_eq!(visited.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn selected_member_error_precedes_a_later_release_stop() {
        #[derive(Debug)]
        struct ReleaseStop<'a> {
            capture: &'a crate::TypedFailureCapture,
            armed: &'a Cell<bool>,
            attempted: &'a Cell<bool>,
        }
        impl crate::ScratchAccount for ReleaseStop<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    assert_eq!(self.capture.capture(), Ok(false));
                    self.attempted.set(true);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        struct State<'a> {
            armed: &'a Cell<bool>,
            failure: &'a mut Option<crate::ObjectModelError<std::io::Error>>,
        }
        fn visit(
            state: &mut State<'_>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, std::io::Error> {
            state.armed.set(true);
            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        }
        fn finish(
            _: &mut State<'_>,
        ) -> Result<Projection, crate::ObjectModelError<std::io::Error>> {
            panic!("completion after failure");
        }
        fn failure(state: &mut State<'_>, source: crate::ObjectModelError<std::io::Error>) {
            *state.failure = Some(source);
        }

        let armed = Cell::new(false);
        let attempted = Cell::new(false);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseStop {
                capture,
                armed: &armed,
                attempted: &attempted,
            };
            let context = SourceContext::charged(&account);
            let provider = NestedProvider::default();
            let mut failure_slot = None;
            let _ = crate::source_object_root(&provider, &mut |node| {
                let crate::SourceNode::Object(value) = node else {
                    panic!("object root")
                };
                let ControlFlow::Continue(preparation) =
                    IndexedMemberPreparation::<State<'_>, std::io::Error>::new(&context, capture)
                        .unwrap()
                else {
                    panic!("unexpected stop")
                };
                let state = State {
                    armed: &armed,
                    failure: &mut failure_slot,
                };
                assert!(matches!(
                    preparation.visit(value, state, visit, finish, failure),
                    Ok(Projection::Stopped)
                ));
                ControlFlow::Break(())
            });
            assert!(attempted.get());
            Err::<(), _>(failure_slot.take().unwrap())
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(crate::ObjectModelError::Members(crate::CollectionSourceError::Element { index: 0, source }))) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
    }

    #[test]
    fn member_typed_stop_precedes_a_later_callback_error() {
        struct State<'a> {
            capture: &'a crate::TypedFailureCapture,
            visits: &'a Cell<usize>,
        }
        fn visit(
            state: &mut State<'_>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, std::io::Error> {
            state.visits.set(state.visits.get() + 1);
            assert_eq!(state.capture.capture(), Ok(true));
            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        }
        fn finish(
            _: &mut State<'_>,
        ) -> Result<Projection, crate::ObjectModelError<std::io::Error>> {
            panic!("completion must not follow the typed stop")
        }
        fn failure(_: &mut State<'_>, _: crate::ObjectModelError<std::io::Error>) {
            panic!("the later callback error must not replace the typed stop")
        }

        let visits = Cell::new(0);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let provider = NestedProvider::default();
            let _ = crate::source_object_root(&provider, &mut |node| {
                let crate::SourceNode::Object(object) = node else {
                    panic!("object root")
                };
                let bootstrap_bytes = size_of::<
                    Result<
                        ControlFlow<
                            (),
                            IndexedMemberPreparation<'_, '_, '_, State<'_>, std::io::Error>,
                        >,
                        crate::ObjectModelError<std::io::Error>,
                    >,
                >() + size_of::<
                    Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>,
                >() + size_of::<crate::ScratchGrant<'_>>()
                    + size_of::<&SourceContext<'_>>()
                    + size_of::<&crate::TypedFailureCapture>()
                    + size_of::<usize>();
                let bootstrap = context.reserve(1, bootstrap_bytes as u64).unwrap();
                let ControlFlow::Continue(preparation) =
                    IndexedMemberPreparation::<State<'_>, std::io::Error>::new(&context, capture)
                        .unwrap()
                else {
                    panic!("unexpected preparation stop")
                };
                let state = State {
                    capture,
                    visits: &visits,
                };
                assert!(matches!(
                    preparation.visit(object, state, visit, finish, failure),
                    Ok(Projection::Stopped)
                ));
                drop(bootstrap);
                ControlFlow::Break(())
            });
            assert_eq!(visits.get(), 1);
            assert_eq!(account.retained(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn prior_typed_stop_prevents_preparation_and_later_callbacks() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let boundary = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                IndexedMemberPreparation::<PreparedCount<'_>, Infallible>::new(&context, capture),
                Ok(ControlFlow::Break(()))
            ));
            assert!(matches!(
                IndexedElementPreparation::<PreparedCount<'_>, Infallible>::new(&context, capture),
                Ok(ControlFlow::Break(()))
            ));
            assert_eq!(account.retained(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn typed_stop_during_finish_precedes_a_later_finish_error() {
        struct State<'a> {
            capture: &'a crate::TypedFailureCapture,
            finished: &'a Cell<bool>,
        }
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn visit(
            _: &mut State<'_>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, std::io::Error> {
            Ok(ControlFlow::Continue(()))
        }
        fn finish(
            state: &mut State<'_>,
        ) -> Result<Projection, crate::ObjectModelError<std::io::Error>> {
            assert_eq!(state.capture.capture(), Ok(true));
            state.finished.set(true);
            Err(crate::ObjectModelError::Declaration {
                source: std::io::Error::from(std::io::ErrorKind::UnexpectedEof),
            })
        }
        fn failure(_: &mut State<'_>, _: crate::ObjectModelError<std::io::Error>) {
            panic!("later failure delivery");
        }

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let finished = Cell::new(false);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let provider = NestedProvider::default();
            let _ = crate::source_object_root(&provider, &mut |node| {
                let crate::SourceNode::Object(value) = node else {
                    panic!("object root")
                };
                let ControlFlow::Continue(preparation) =
                    IndexedMemberPreparation::<State<'_>, std::io::Error>::new(&context, capture)
                        .unwrap()
                else {
                    panic!("unexpected stop")
                };
                let state = State {
                    capture,
                    finished: &finished,
                };
                assert!(matches!(
                    preparation.visit(value, state, visit, finish, failure),
                    Ok(Projection::Stopped)
                ));
                ControlFlow::Break(())
            });
            assert!(finished.get());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(boundary, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn stop_during_preparation_admission_precedes_refusal_and_construction() {
        #[derive(Debug)]
        struct StoppingAccount<'a> {
            capture: &'a crate::TypedFailureCapture,
            refused: bool,
            releases: Cell<usize>,
        }
        impl crate::ScratchAccount for StoppingAccount<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                assert_eq!(self.capture.capture(), Ok(true));
                if self.refused {
                    Err(crate::ScratchRefusal)
                } else {
                    Ok(crate::SourceScratchReceipt::raw())
                }
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                self.releases.set(self.releases.get() + 1);
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        for refused in [false, true] {
            for sequence in [false, true] {
                let outcome = crate::with_typed_failure_scope(|capture| {
                    let account = StoppingAccount {
                        capture,
                        refused,
                        releases: Cell::new(0),
                    };
                    let context = SourceContext::charged(&account);
                    if sequence {
                        assert!(matches!(
                            IndexedElementPreparation::<PreparedCount<'_>, Infallible>::new(
                                &context, capture
                            ),
                            Ok(ControlFlow::Break(()))
                        ));
                    } else {
                        assert!(matches!(
                            IndexedMemberPreparation::<PreparedCount<'_>, Infallible>::new(
                                &context, capture
                            ),
                            Ok(ControlFlow::Break(()))
                        ));
                    }
                    assert_eq!(account.releases.get(), usize::from(!refused));
                    Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                });
                assert!(
                    matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
                );
            }
        }
    }

    #[test]
    fn concrete_member_state_has_a_one_byte_exact_admission_boundary() {
        type Grant<'a> = crate::ScratchGrant<'a>;
        type Payload = [u8; 128];
        type Preparation<'a> = IndexedMemberPreparation<'a, 'a, 'a, Payload, Infallible>;
        type Failure = crate::ObjectModelError<Infallible>;
        let arguments = size_of::<&SourceObject<'_>>()
            + size_of::<&SourceObject<'_>>()
            + size_of::<
                for<'text> fn(
                    &mut Payload,
                    WireText<'text>,
                    SourceOccurrence<'_>,
                ) -> Result<ControlFlow<()>, Infallible>,
            >()
            + size_of::<
                for<'text> fn(
                    &mut Payload,
                    WireText<'text>,
                    SourceOccurrence<'_>,
                ) -> Result<ControlFlow<()>, Infallible>,
            >();
        let allocation = size_of::<(
            Result<Grant<'_>, crate::ScratchRefusal>,
            Result<ControlFlow<()>, crate::ProjectionError>,
        )>();
        let preparation_reply = size_of::<Result<ControlFlow<(), Preparation<'_>>, Failure>>();
        let grant_reply = size_of::<Result<ControlFlow<(), Grant<'_>>, Failure>>();
        let admission = allocation.max(preparation_reply).max(grant_reply)
            + size_of::<(&SourceContext<'_>, &crate::TypedFailureCapture, usize)>();
        let selected = size_of::<(Failure, Result<bool, crate::ProjectionError>)>();
        let completed = size_of::<(Result<Projection, Failure>, bool)>();
        let delivery = size_of::<Preparation<'_>>()
            + size_of::<(
                &mut Payload,
                fn(&mut Payload) -> Result<Projection, Failure>,
                fn(&mut Payload, Failure),
            )>()
            + selected.max(completed);
        let bytes = size_of::<Payload>() + arguments + admission.max(delivery);
        let required = u64::try_from(bytes).unwrap();
        for limit in [required, required + 1, required + 2] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let constructed = Cell::new(false);
            let boundary = crate::with_typed_failure_scope(|capture| {
                let preparation =
                    IndexedMemberPreparation::<Payload, Infallible>::new(&context, capture)?;
                let ControlFlow::Continue(preparation) = preparation else {
                    panic!("unexpected stop")
                };
                constructed.set(true);
                let payload = [7; 128];
                assert_eq!(payload[0], 7);
                assert_eq!(account.retained(), 1 + required);
                drop(preparation);
                Ok::<_, crate::ObjectModelError<Infallible>>(())
            });
            if limit == required {
                assert!(matches!(
                    boundary,
                    Err(crate::TypedFailureBoundaryError::Operation(
                        crate::ObjectModelError::Members(crate::CollectionSourceError::Producer(
                            crate::ProjectionError::Scratch(_)
                        ))
                    ))
                ));
                assert!(!constructed.get());
                assert_eq!(account.refusal(), Some((1, required)));
            } else {
                assert!(boundary.is_ok());
                assert!(constructed.get());
            }
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn local_member_stop_prevents_finish_and_failure_delivery() {
        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        fn stop(
            _: &mut (),
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            Ok(ControlFlow::Break(()))
        }
        fn finish(_: &mut ()) -> Result<Projection, crate::ObjectModelError<Infallible>> {
            panic!("finish after stop");
        }
        fn failure(_: &mut (), _: crate::ObjectModelError<Infallible>) {
            panic!("failure after neutral stop");
        }

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let boundary = crate::with_typed_failure_scope(|capture| {
            let provider = NestedProvider::default();
            let _ = crate::source_object_root(&provider, &mut |node| {
                let crate::SourceNode::Object(value) = node else {
                    panic!("object root")
                };
                let ControlFlow::Continue(preparation) =
                    IndexedMemberPreparation::<(), Infallible>::new(&context, capture).unwrap()
                else {
                    panic!("unexpected stop")
                };
                assert!(matches!(
                    preparation.visit(value, (), stop, finish, failure),
                    Ok(Projection::Stopped)
                ));
                ControlFlow::Break(())
            });
            Ok::<_, Infallible>(())
        });
        assert!(boundary.is_ok());
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn indexed_preparation_keeps_state_admitted_through_unwind_and_reuse() {
        struct State<'a> {
            account: &'a LimitedScratchAccount,
            observed: &'a Cell<bool>,
        }
        impl Drop for State<'_> {
            fn drop(&mut self) {
                self.observed.set(self.account.retained() > 1);
            }
        }
        fn panic_visit(
            _: &mut State<'_>,
            _: WireText<'_>,
            _: SourceOccurrence<'_>,
        ) -> Result<ControlFlow<()>, Infallible> {
            panic!("visitor unwind");
        }
        fn finish(_: &mut State<'_>) -> Result<Projection, crate::ObjectModelError<Infallible>> {
            panic!("finish after unwind");
        }
        fn failure(_: &mut State<'_>, _: crate::ObjectModelError<Infallible>) {
            panic!("failure after unwind");
        }

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let observed = Cell::new(false);
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = crate::with_typed_failure_scope(|capture| {
                let provider = NestedProvider::default();
                let _ = crate::source_object_root(&provider, &mut |node| {
                    let crate::SourceNode::Object(value) = node else {
                        panic!("object root")
                    };
                    let ControlFlow::Continue(preparation) =
                        IndexedMemberPreparation::<State<'_>, Infallible>::new(&context, capture)
                            .unwrap()
                    else {
                        panic!("unexpected stop")
                    };
                    let state = State {
                        account: &account,
                        observed: &observed,
                    };
                    let _ = preparation.visit(value, state, panic_visit, finish, failure);
                    ControlFlow::Continue(())
                });
                Ok::<_, Infallible>(())
            });
        }));
        assert!(unwind.is_err());
        assert!(observed.get());
        assert_eq!(account.retained(), 1);
        assert!(crate::projection_checkpoint().unwrap().is_continue());
        let reused = crate::with_typed_failure_scope(|capture| {
            let provider = NestedProvider::default();
            let count = Cell::new(0);
            let failed = Cell::new(false);
            let _ = crate::source_object_root(&provider, &mut |node| {
                let crate::SourceNode::Object(value) = node else {
                    panic!("object root")
                };
                let ControlFlow::Continue(preparation) = IndexedMemberPreparation::<
                    PreparedCount<'_>,
                    Infallible,
                >::new(&context, capture)
                .unwrap() else {
                    panic!("unexpected stop")
                };
                let state = PreparedCount {
                    count: &count,
                    failed: &failed,
                };
                assert!(matches!(
                    preparation.visit(
                        value,
                        state,
                        count_prepared_member,
                        finish_prepared,
                        store_prepared_failure
                    ),
                    Ok(Projection::Completed)
                ));
                ControlFlow::Continue(())
            });
            assert_eq!(count.get(), 1);
            assert!(!failed.get());
            Ok::<_, Infallible>(())
        });
        assert!(reused.is_ok());
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn explicit_state_visitation_refuses_before_provider_and_preserves_sibling() {
        for limit in [1, u64::MAX] {
            for sequence in [false, true] {
                let account = LimitedScratchAccount::new(limit);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                let provider = NestedProvider::default();
                let boundary = crate::with_typed_failure_scope(|capture| {
                    let mut count = 0;
                    let mut outcome = None;
                    if sequence {
                        let _ = crate::source_sequence_root(&provider, &mut |node| {
                            let crate::SourceNode::Sequence(value) = node else {
                                panic!("sequence root")
                            };
                            outcome = Some(visit_source_element_identities_with_state_in(
                                &context,
                                capture,
                                value,
                                &mut count,
                                count_element,
                            ));
                            if limit == 1 {
                                ControlFlow::Break(())
                            } else {
                                ControlFlow::Continue(())
                            }
                        });
                    } else {
                        let _ = crate::source_object_root(&provider, &mut |node| {
                            let crate::SourceNode::Object(value) = node else {
                                panic!("object root")
                            };
                            outcome = Some(visit_source_member_identities_with_state_in(
                                &context,
                                capture,
                                value,
                                &mut count,
                                count_member,
                            ));
                            if limit == 1 {
                                ControlFlow::Break(())
                            } else {
                                ControlFlow::Continue(())
                            }
                        });
                    }
                    let outcome = outcome.unwrap();
                    if limit == 1 {
                        assert!(matches!(
                            &outcome,
                            Err(crate::ObjectModelError::Members(
                                crate::CollectionSourceError::Producer(
                                    crate::ProjectionError::Scratch(_)
                                )
                            ))
                        ));
                        assert_eq!(provider.calls.get(), 0);
                        assert_eq!(count, 0);
                        Err(outcome.unwrap_err())
                    } else {
                        assert!(matches!(outcome, Ok(Projection::Completed)));
                        assert_eq!(count, 1);
                        Ok(())
                    }
                });
                if limit == 1 {
                    assert!(matches!(
                        boundary,
                        Err(crate::TypedFailureBoundaryError::Operation(
                            crate::ObjectModelError::Members(
                                crate::CollectionSourceError::Producer(
                                    crate::ProjectionError::Scratch(_)
                                )
                            )
                        ))
                    ));
                } else {
                    assert!(boundary.is_ok());
                }
                assert_eq!(account.retained(), 1);
                drop(sibling);
                assert_eq!(account.retained(), 0);
            }
        }
    }
}
