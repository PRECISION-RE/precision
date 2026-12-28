use std::{error::Error, ops::ControlFlow};

use super::{CollectionState, preparation::CollectionPreparation};
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::{
    CollectionSourceError, Projection, ProjectionError, ScratchGrant, projection_checkpoint,
};

/// Retains concrete collection state and callbacks through producer completion.
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
pub(in crate::source) fn admitted_collection<
    'context,
    'account,
    E: Error + 'static,
    Consumer: ?Sized,
    State,
    Producer,
>(
    preparation: CollectionPreparation<'context, 'account, State, Producer, E>,
    visitor: &mut Consumer,
    consumer: ScratchGrant<'account>,
    state: State,
    constructor: fn(State) -> Producer,
    producer_additional_bytes: usize,
    enclosing_capture: Option<&crate::TypedFailureCapture>,
) -> Result<Projection, CollectionSourceError<E>>
where
    Producer: FnOnce(
        &mut CollectionState<'_, E>,
        &mut Consumer,
        ScratchGrant<'account>,
    ) -> Result<ControlFlow<()>, ProjectionError>,
{
    let context = preparation.context;
    let producer_error = CollectionSourceError::Producer;
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let owner_bytes = size_of::<(
        CollectionPreparation<'context, 'account, State, Producer, E>,
        ScratchGrant<'_>,
        ScratchGrant<'_>,
        crate::TypedFailureCapture,
    )>()
    .saturating_add(size_of::<Option<&crate::TypedFailureCapture>>())
    .saturating_add(size_of::<Result<ScratchGrant<'_>, crate::ScratchRefusal>>())
    .saturating_add(size_of::<
        Result<ScratchGrant<'_>, crate::traversal::root_scope::Located>,
    >())
    .saturating_add(size_of::<
        Result<ControlFlow<(), ScratchGrant<'_>>, crate::traversal::root_scope::Located>,
    >())
    .saturating_add(size_of::<
        Result<ControlFlow<(), ScratchGrant<'_>>, crate::traversal::root_scope::Located>,
    >())
    .saturating_add(size_of::<ScratchGrant<'_>>())
    .saturating_add(size_of::<ScratchGrant<'_>>())
    .saturating_add(size_of::<ScratchGrant<'_>>())
    .saturating_add(size_of::<Result<Projection, CollectionSourceError<E>>>())
    .saturating_add(size_of::<Result<Projection, CollectionSourceError<E>>>());
    let frame = context
        .reserve(1, u64::try_from(owner_bytes).unwrap_or(u64::MAX))
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let owner = (
        preparation,
        consumer,
        frame.map_err(|located| producer_error(located.cause))?,
        crate::TypedFailureCapture::new(),
    );
    let capture = enclosing_capture.unwrap_or(&owner.3);
    let outcome = {
        let ControlFlow::Continue(handoff) =
            crate::traversal::protocol_slot_transfer::admit_handoff::<CollectionState<'_, E>>(
                context,
            )
            .map_err(|located| producer_error(located.cause))?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(mut collection) =
            ProtocolSlot::new_checked_in_from_state_transfer(
                context,
                0,
                capture,
                CollectionState::<E>::with_capture,
            )
            .map_err(|located| producer_error(located.cause))?
        else {
            return Ok(Projection::Stopped);
        };
        if collection
            .finish_construction()
            .map_err(|located| producer_error(located.cause))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        drop(handoff);
        if projection_checkpoint().map_err(producer_error)?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bootstrap = context
            .reserve(
                1,
                u64::try_from(producer_additional_bytes).unwrap_or(u64::MAX),
            )
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
        if projection_checkpoint().map_err(producer_error)?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bootstrap = bootstrap.map_err(|located| producer_error(located.cause))?;
        let ControlFlow::Continue(handoff) =
            crate::traversal::protocol_slot_transfer::admit_handoff::<Producer>(context)
                .map_err(|located| producer_error(located.cause))?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(mut producer) = ProtocolSlot::new_checked_in_from_state_transfer(
            context,
            size_of::<ScratchGrant<'account>>(),
            state,
            constructor,
        )
        .map_err(|located| producer_error(located.cause))?
        else {
            return Ok(Projection::Stopped);
        };
        if producer
            .finish_construction()
            .map_err(|located| producer_error(located.cause))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        drop(handoff);
        if projection_checkpoint().map_err(producer_error)?.is_break() {
            return Ok(Projection::Stopped);
        }
        drop(owner.0);
        if projection_checkpoint().map_err(producer_error)?.is_break() {
            return Ok(Projection::Stopped);
        }
        let outcomes = context
            .reserve(
                1,
                (size_of::<Result<ControlFlow<()>, ProjectionError>>()
                    + size_of::<Result<Projection, CollectionSourceError<E>>>()
                    + size_of::<ScratchGrant<'_>>()) as u64,
            )
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
        if projection_checkpoint().map_err(producer_error)?.is_break() {
            return Ok(Projection::Stopped);
        }
        let _outcomes = outcomes.map_err(|located| producer_error(located.cause))?;
        let delivered =
            (producer.resident.slot.value)(&mut collection.resident.slot.value, visitor, bootstrap);
        match delivered {
            Ok(flow) => collection.resident.slot.value.finish(flow),
            Err(source) => {
                if collection.resident.slot.value.failure.is_some() {
                    collection
                        .resident
                        .slot
                        .value
                        .finish(ControlFlow::Break(()))
                } else {
                    match capture.capture() {
                        Ok(true) => Err(producer_error(source)),
                        Ok(false) => collection
                            .resident
                            .slot
                            .value
                            .finish(ControlFlow::Break(())),
                        Err(prior) => Err(producer_error(prior)),
                    }
                }
            }
        }
    };
    drop(owner.2);
    drop(owner.1);
    let checkpoint = projection_checkpoint().map_err(producer_error);
    drop(owner.3);
    match outcome {
        Err(source) => Err(source),
        Ok(projection) => match checkpoint? {
            ControlFlow::Continue(()) => Ok(projection),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceContext;
    use crate::source::test_support::NestedProvider;
    use crate::traversal::visitation_protocol::visitation_protocol;
    use crate::{
        ProjectionVisitError, SourceNode, source_object_root, source_sequence_root,
        visit_source_element_occurrences_in, visit_source_field_occurrences_in,
        visit_source_member_occurrences_in,
    };
    use std::convert::Infallible;

    #[test]
    fn collection_preparation_handoff_stops_before_the_producer() {
        use std::cell::Cell;

        // Consumer, construction and invocation grants coexist at this handoff.
        const LIVE_HANDOFF_GRANTS: usize = 3;

        fn producer<'account, Visitor>(
            calls: &'account Cell<usize>,
        ) -> impl FnOnce(
            &mut CollectionState<'_, Infallible>,
            &mut Visitor,
            ScratchGrant<'account>,
        ) -> Result<ControlFlow<()>, ProjectionError>
        + 'account {
            move |_, _, _| {
                calls.set(calls.get() + 1);
                Ok(ControlFlow::Continue(()))
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account =
                crate::source::test_support::GrantCountStop::new(capture, LIVE_HANDOFF_GRANTS);
            let context = SourceContext::charged(&account);
            let calls = Cell::new(0);
            let mut visitor = |_: SourceNode<'_>| -> Result<ControlFlow<()>, Infallible> {
                panic!("stopped collection consumer")
            };
            let ControlFlow::Continue(consumer) =
                super::super::admit_consumer::<Infallible, _>(&context, &visitor).unwrap()
            else {
                panic!("unexpected consumer stop")
            };
            let ControlFlow::Continue(mut preparation) =
                CollectionPreparation::new(&context).unwrap()
            else {
                panic!("unexpected preparation stop")
            };
            let result = match preparation.finish_construction().unwrap() {
                ControlFlow::Break(()) => {
                    drop(preparation);
                    drop(consumer);
                    Ok(Projection::Stopped)
                }
                ControlFlow::Continue(()) => {
                    preparation.visit(&mut visitor, consumer, &calls, producer::<_>, 0, None)
                }
            };
            assert!(matches!(result, Ok(Projection::Stopped)));
            assert_eq!(calls.get(), 0);
            assert!(account.attempted());
            assert_eq!(account.live(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn selected_element_error_survives_collection_grant_release_and_later_producer_error() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceValue, SourceVisitor};
        use std::cell::Cell;

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct ReleaseAttempt {
            #[builder(default)]
            armed: Cell<bool>,
            #[builder(default)]
            attempted: Cell<bool>,
            #[builder(default)]
            saw_stop: Cell<bool>,
        }
        impl ScratchAccount for ReleaseAttempt {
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
                    self.saw_stop
                        .set(crate::traversal::typed_failure_scope::pending_typed_failure());
                    crate::traversal::root_scope::record_fault(ProjectionError::RepeatedRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }
        #[derive(Debug)]
        struct Scalar;
        impl SourceValue for Scalar {
            fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                visitor(SourceNode::Null)
            }
        }
        fn producer<'account, Visitor>(
            account: &'account ReleaseAttempt,
        ) -> impl FnOnce(
            &mut CollectionState<'_, std::io::Error>,
            &mut Visitor,
            ScratchGrant<'account>,
        ) -> Result<ControlFlow<()>, ProjectionError>
        + 'account
        where
            Visitor: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, std::io::Error>,
        {
            move |state, visitor, bootstrap| {
                drop(bootstrap);
                assert!(state.visit(None, &Scalar, visitor).is_break());
                account.armed.set(true);
                Err(ProjectionError::ZeroRoot)
            }
        }

        let account = ReleaseAttempt::builder().build();
        let context = SourceContext::charged(&account);
        let mut visitor = |_: SourceNode<'_>| {
            Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        };
        let ControlFlow::Continue(consumer) =
            super::super::admit_consumer::<std::io::Error, _>(&context, &visitor).unwrap()
        else {
            panic!("unexpected consumer stop")
        };
        let ControlFlow::Continue(preparation) = CollectionPreparation::new(&context).unwrap()
        else {
            panic!("unexpected preparation stop")
        };
        let outcome = preparation.visit(&mut visitor, consumer, &account, producer::<_>, 0, None);
        assert!(account.attempted.get());
        assert!(account.saw_stop.get());
        assert!(
            matches!(outcome, Err(CollectionSourceError::Element { index: 0, source }) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }

    #[test]
    fn field_error_retains_the_enclosing_capture_through_release() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal};
        use std::cell::Cell;

        #[derive(Debug)]
        struct Account<'a> {
            capture: &'a crate::TypedFailureCapture,
            armed: Cell<bool>,
            attempted: Cell<bool>,
        }
        impl ScratchAccount for Account<'_> {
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
                    assert_eq!(self.capture.capture(), Ok(false));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = Account {
                capture,
                armed: Cell::new(false),
                attempted: Cell::new(false),
            };
            let context = SourceContext::charged(&account);
            let provider = NestedProvider::default();
            let mut result = None;
            let _ = source_object_root(&provider, &mut |source| {
                result = Some(crate::visit_source_field_occurrences_in_with_capture(
                    &context,
                    source,
                    "nested",
                    0,
                    &mut |_, _, _| {
                        account.armed.set(true);
                        Err::<ControlFlow<()>, _>(std::io::Error::from(
                            std::io::ErrorKind::UnexpectedEof,
                        ))
                    },
                    capture,
                ));
                ControlFlow::Break(())
            });
            assert!(account.attempted.get());
            assert!(capture.owns_stop());
            assert!(
                matches!(result, Some(Err(crate::SourceFieldVisitError::Occurrences(CollectionSourceError::Element { index: 0, source }))) if source.kind() == std::io::ErrorKind::UnexpectedEof)
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
    }

    #[test]
    fn field_fallback_retains_its_error_during_every_armed_release() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};
        use std::cell::Cell;

        #[derive(Debug)]
        struct Account<'capture> {
            later_capture: &'capture crate::TypedFailureCapture,
            armed: Cell<bool>,
            attempts: Cell<usize>,
            retained: Cell<u64>,
        }

        impl ScratchAccount for Account<'_> {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                let retained = self
                    .retained
                    .get()
                    .checked_add(bytes)
                    .ok_or(ScratchRefusal)?;
                self.retained.set(retained);
                Ok(SourceScratchReceipt::raw())
            }

            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.retained.set(self.retained.get() - count * size);
                if self.armed.get() {
                    self.attempts.set(self.attempts.get() + 1);
                    assert_eq!(self.later_capture.capture(), Ok(false));
                }
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let later = crate::with_typed_failure_scope(|capture| {
            let account = Account {
                later_capture: capture,
                armed: Cell::new(false),
                attempts: Cell::new(0),
                retained: Cell::new(0),
            };
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let provider = NestedProvider::default();
            let delivered = source_object_root(&provider, &mut |source| {
                let outcome = crate::visit_source_field_occurrences_in(
                    &context,
                    source,
                    "nested",
                    0,
                    &mut |_, _, _| {
                        account.armed.set(true);
                        Err::<ControlFlow<()>, _>(std::io::Error::from(
                            std::io::ErrorKind::Interrupted,
                        ))
                    },
                );
                assert!(
                    matches!(outcome, Err(crate::SourceFieldVisitError::Occurrences(
                    CollectionSourceError::Element { index: 0, source },
                )) if source.kind() == std::io::ErrorKind::Interrupted)
                );
                ControlFlow::Continue(())
            });
            assert!(delivered.is_continue());
            account.armed.set(false);
            assert!(account.attempts.get() > 1);
            assert_eq!(account.retained.get(), 32);
            assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
            Ok::<(), std::io::Error>(())
        });
        assert!(later.is_ok());
    }

    #[test]
    fn earlier_enclosing_stop_prevents_field_shape_failure() {
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let result = crate::visit_source_field_occurrences_in_with_capture::<Infallible>(
                &SourceContext::refusing(),
                SourceNode::Null,
                "field",
                0,
                &mut |_, _, _| panic!("prior stop must precede the field callback"),
                capture,
            );
            assert!(matches!(result, Ok(Projection::Stopped)));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn earlier_collection_protocol_fault_precedes_a_later_release_stop() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal};
        use std::cell::Cell;

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct ReleaseAttempt<'scope> {
            capture: &'scope crate::TypedFailureCapture,
            #[builder(default)]
            armed: Cell<bool>,
            #[builder(default)]
            attempted: Cell<Option<Result<bool, ProjectionError>>>,
        }
        impl ScratchAccount for ReleaseAttempt<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.attempted.set(Some(self.capture.capture()));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }
        fn producer<'account, 'capture: 'account, Visitor>(
            account: &'account ReleaseAttempt<'capture>,
        ) -> impl FnOnce(
            &mut CollectionState<'_, Infallible>,
            &mut Visitor,
            ScratchGrant<'account>,
        ) -> Result<ControlFlow<()>, ProjectionError>
        + 'account {
            move |_, _, bootstrap| {
                drop(bootstrap);
                crate::traversal::root_scope::record_fault(ProjectionError::ZeroRoot);
                account.armed.set(true);
                Err(ProjectionError::RepeatedRoot)
            }
        }

        let boundary = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseAttempt::builder().capture(capture).build();
            let context = SourceContext::charged(&account);
            let mut visitor =
                |_: SourceNode<'_>| Ok::<ControlFlow<()>, Infallible>(ControlFlow::Continue(()));
            let ControlFlow::Continue(consumer) =
                super::super::admit_consumer::<Infallible, _>(&context, &visitor).unwrap()
            else {
                panic!("unexpected consumer stop")
            };
            let ControlFlow::Continue(preparation) = CollectionPreparation::new(&context).unwrap()
            else {
                panic!("unexpected preparation stop")
            };
            let outcome =
                preparation.visit(&mut visitor, consumer, &account, producer::<_>, 0, None);
            assert_eq!(
                account.attempted.get(),
                Some(Err(ProjectionError::ZeroRoot))
            );
            assert!(matches!(
                outcome,
                Err(CollectionSourceError::Producer(ProjectionError::ZeroRoot))
            ));
            Ok::<(), Infallible>(())
        });
        assert!(boundary.is_ok());
        assert_eq!(projection_checkpoint(), Ok(ControlFlow::Continue(())));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn member_and_element_adapters_keep_the_first_child_error() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal};
        use std::cell::Cell;

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct ReleaseAttempt {
            #[builder(default)]
            retained: Cell<u64>,
            #[builder(default)]
            armed: Cell<bool>,
            #[builder(default)]
            attempted: Cell<bool>,
            #[builder(default)]
            saw_stop: Cell<bool>,
        }
        impl ScratchAccount for ReleaseAttempt {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.retained.set(
                    self.retained
                        .get()
                        .checked_add(bytes)
                        .ok_or(ScratchRefusal)?,
                );
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.retained.set(self.retained.get() - count * size);
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    self.saw_stop
                        .set(crate::traversal::typed_failure_scope::pending_typed_failure());
                    crate::traversal::root_scope::record_fault(ProjectionError::RepeatedRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        for sequence in [false, true] {
            let account = ReleaseAttempt::builder().build();
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let provider = NestedProvider::default();
            let visited = Cell::new(0);
            let mut outcome = None;
            if sequence {
                assert!(
                    source_sequence_root(&provider, &mut |node| {
                        let SourceNode::Sequence(sequence) = node else {
                            panic!("sequence")
                        };
                        outcome = Some(visit_source_element_occurrences_in(
                            &context,
                            sequence,
                            &mut |_, child| {
                                assert!(matches!(child, SourceNode::Object(_)));
                                visited.set(visited.get() + 1);
                                account.armed.set(true);
                                Err::<ControlFlow<()>, _>(std::io::Error::from(
                                    std::io::ErrorKind::UnexpectedEof,
                                ))
                            },
                        ));
                        ControlFlow::Continue(())
                    })
                    .is_continue()
                );
            } else {
                assert!(
                    source_object_root(&provider, &mut |node| {
                        let SourceNode::Object(object) = node else {
                            panic!("object")
                        };
                        outcome = Some(visit_source_member_occurrences_in(
                            &context,
                            object,
                            &mut |name, _, child| {
                                assert!(matches!(name, crate::WireText::Utf8("nested")));
                                assert!(matches!(child, SourceNode::Object(_)));
                                visited.set(visited.get() + 1);
                                account.armed.set(true);
                                Err::<ControlFlow<()>, _>(std::io::Error::from(
                                    std::io::ErrorKind::UnexpectedEof,
                                ))
                            },
                        ));
                        ControlFlow::Continue(())
                    })
                    .is_continue()
                );
            }
            assert!(
                matches!(outcome, Some(Err(CollectionSourceError::Element { index: 0, source })) if source.kind() == std::io::ErrorKind::UnexpectedEof)
            );
            assert_eq!(visited.get(), 1);
            assert_eq!(provider.calls.get(), 1);
            assert!(account.attempted.get());
            assert!(account.saw_stop.get());
            assert_eq!(account.retained.get(), 1);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
        }
    }

    #[test]
    fn inherited_typed_stop_precedes_collection_admission_and_field_shape_checks() {
        let context = SourceContext::refusing();
        let provider = NestedProvider::default();
        let error = visitation_protocol(|deliver| {
            assert!(
                deliver(&mut || Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)))
                    .is_break()
            );
            assert!(
                source_object_root(&provider, &mut |node| {
                    let SourceNode::Object(object) = node else {
                        panic!("object")
                    };
                    assert_eq!(
                        visit_source_member_occurrences_in::<Infallible>(
                            &context,
                            object,
                            &mut |_, _, _| panic!("stopped member"),
                        )
                        .unwrap(),
                        Projection::Stopped
                    );
                    for source in [node, SourceNode::Null] {
                        assert_eq!(
                            visit_source_field_occurrences_in::<Infallible>(
                                &context,
                                source,
                                "nested",
                                0,
                                &mut |_, _, _| panic!("stopped field"),
                            )
                            .unwrap(),
                            Projection::Stopped
                        );
                    }
                    ControlFlow::Continue(())
                })
                .is_continue()
            );
            assert!(
                source_sequence_root(&provider, &mut |node| {
                    let SourceNode::Sequence(sequence) = node else {
                        panic!("sequence")
                    };
                    assert_eq!(
                        visit_source_element_occurrences_in::<Infallible>(
                            &context,
                            sequence,
                            &mut |_, _| panic!("stopped element"),
                        )
                        .unwrap(),
                        Projection::Stopped
                    );
                    ControlFlow::Continue(())
                })
                .is_continue()
            );
            assert_eq!(provider.calls.get(), 0);
            ControlFlow::Continue(())
        })
        .unwrap_err();
        assert!(
            matches!(error, ProjectionVisitError::Visitor { source } if source.kind() == std::io::ErrorKind::WouldBlock)
        );
        assert!(projection_checkpoint().unwrap().is_continue());
    }

    #[test]
    fn collection_frames_preserve_a_stop_during_admission() {
        use crate::source::test_support::StoppingScratchAccount;
        for refused in [false, true] {
            for sequence in [false, true] {
                for slot in 0..7 {
                    let outcome = crate::with_typed_failure_scope(|capture| {
                        let account = StoppingScratchAccount::new(capture, refused);
                        let context = SourceContext::charged(&account);
                        let sibling = context.reserve(1, 1).unwrap();
                        let provider = NestedProvider::default();
                        account.arm_after(slot);
                        let mut projected = None;
                        if sequence {
                            assert!(
                                source_sequence_root(&provider, &mut |node| {
                                    let SourceNode::Sequence(sequence) = node else {
                                        panic!("sequence");
                                    };
                                    projected =
                                        Some(visit_source_element_occurrences_in::<Infallible>(
                                            &context,
                                            sequence,
                                            &mut |_, _| panic!("stopped element"),
                                        ));
                                    ControlFlow::Continue(())
                                })
                                .is_continue()
                            );
                        } else {
                            assert!(
                                source_object_root(&provider, &mut |node| {
                                    let SourceNode::Object(object) = node else {
                                        panic!("object");
                                    };
                                    projected =
                                        Some(visit_source_member_occurrences_in::<Infallible>(
                                            &context,
                                            object,
                                            &mut |_, _, _| panic!("stopped member"),
                                        ));
                                    ControlFlow::Continue(())
                                })
                                .is_continue()
                            );
                        }
                        assert!(matches!(projected, Some(Ok(Projection::Stopped))));
                        assert_eq!(provider.calls.get(), 0);
                        assert_eq!(account.retained(), 1);
                        drop(sibling);
                        assert_eq!(account.retained(), 0);
                        Err::<(), _>(std::io::Error::other("original collection stop"))
                    });
                    assert!(
                        matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original collection stop")
                    );
                }
            }
        }
    }
}
