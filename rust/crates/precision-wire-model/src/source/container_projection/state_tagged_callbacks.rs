use super::tag_decoder::DecodeStep;
use std::{error::Error, ops::ControlFlow};

use super::tag_acquisition::{TagAcquisition, TagSelection};
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::traversal::protocol_slot_resident::ProtocolSlotResident;
use crate::traversal::root_scope::Located;
use crate::{
    BufferedSource, Projection, ScratchGrant, ScratchRefusal, SourceContext, SourceContract,
    SourceNode, SourceValue, TaggedSourceError, TypedFailureCapture,
};

struct Decoder<State, Tag, E: Error + 'static> {
    state: State,
    decode: DecodeStep<State, Tag, E>,
}

struct Consumer<'capture, State, Tag> {
    state: State,
    capture: &'capture TypedFailureCapture,
    consume: for<'source> fn(
        &TypedFailureCapture,
        &mut State,
        &Tag,
        BufferedSource<'source>,
    ) -> ControlFlow<()>,
}

fn decoder<'call, State: 'call, Tag: 'call, E: Error + 'static>(
    mut state: Decoder<State, Tag, E>,
) -> impl FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E> + 'call {
    move |source| (state.decode)(&mut state.state, source)
}

fn consumer<'call, State: 'call, Tag: 'call>(
    mut state: Consumer<'call, State, Tag>,
) -> impl for<'source> FnMut(&Tag, BufferedSource<'source>) -> ControlFlow<()> + 'call {
    move |tag, source| (state.consume)(state.capture, &mut state.state, tag, source)
}

fn frame_bytes<'call, DecodeState, ConsumerState, Tag, E, Decode, Visit>(
    _: fn(Decoder<DecodeState, Tag, E>) -> Decode,
    _: fn(Consumer<'call, ConsumerState, Tag>) -> Visit,
) -> usize
where
    E: Error + 'static,
{
    type Resident<'account, Value> = ControlFlow<(), ProtocolSlotResident<'account, Value>>;
    type Grant<'account> = ScratchGrant<'account>;

    let callback_result_bytes = size_of::<(
        Result<Resident<'_, Decode>, Located>,
        Result<Resident<'_, Decode>, TaggedSourceError<E>>,
    )>()
    .max(size_of::<(
        Result<Resident<'_, Visit>, Located>,
        Result<Resident<'_, Visit>, TaggedSourceError<E>>,
    )>());
    [
        size_of::<(
            &SourceContext<'_>,
            &TypedFailureCapture,
            SourceNode<'_>,
            &'static str,
            SourceContract,
        )>(),
        size_of::<Option<Decoder<DecodeState, Tag, E>>>(),
        size_of::<Option<Consumer<'call, ConsumerState, Tag>>>(),
        size_of::<fn(Decoder<DecodeState, Tag, E>) -> Decode>(),
        size_of::<fn(Consumer<'call, ConsumerState, Tag>) -> Visit>(),
        callback_result_bytes,
        size_of::<Result<Grant<'_>, ScratchRefusal>>(),
        size_of::<Result<Grant<'_>, TaggedSourceError<E>>>(),
        size_of::<Grant<'_>>(),
        size_of::<Result<Projection, TaggedSourceError<E>>>(),
    ]
    .into_iter()
    .fold(0, usize::saturating_add)
}

fn select_slot_result<E: Error + 'static, Value>(
    capture: &TypedFailureCapture,
    result: Result<ControlFlow<(), Value>, Located>,
) -> Result<ControlFlow<(), Value>, TaggedSourceError<E>> {
    match result {
        Ok(flow) => Ok(flow),
        Err(located) => super::staged_tagged_source::select_tagged_result(
            capture,
            Err(TaggedSourceError::Projection {
                source: located.cause,
            }),
        )
        .map(|_| ControlFlow::Break(())),
    }
}

/// Acquires a tagged source using explicit decoder and consumer states.
/// The caller owns state, handler, bootstrap and result storage through classification and transfer.
///
/// # Errors
/// Original account, tag, acquisition or producer failure.
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub fn acquire_tagged_source_with_state_in<DecodeState, ConsumerState, Tag, E: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    decode_state: DecodeState,
    decode: DecodeStep<DecodeState, Tag, E>,
    consumer_state: ConsumerState,
    consume: for<'payload> fn(
        &TypedFailureCapture,
        &mut ConsumerState,
        &Tag,
        BufferedSource<'payload>,
    ) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    tagged_with_state(
        context,
        capture,
        source,
        name,
        SourceContract::Direct,
        decode_state,
        decode,
        consumer_state,
        consume,
    )
}

/// Selects a tag from acquired content using explicit decoder and consumer states.
/// The caller owns state, handler, bootstrap and result storage through classification and transfer.
///
/// # Errors
/// Original account, tag, acquisition or producer failure.
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub fn with_buffered_tagged_source_with_state_in<
    DecodeState,
    ConsumerState,
    Tag,
    E: Error + 'static,
>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    source: BufferedSource<'_>,
    name: &'static str,
    decode_state: DecodeState,
    decode: DecodeStep<DecodeState, Tag, E>,
    consumer_state: ConsumerState,
    consume: for<'payload> fn(
        &TypedFailureCapture,
        &mut ConsumerState,
        &Tag,
        BufferedSource<'payload>,
    ) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    tagged_with_state(
        context,
        capture,
        source.node(),
        name,
        SourceContract::Buffered,
        decode_state,
        decode,
        consumer_state,
        consume,
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
fn tagged_with_state<DecodeState, ConsumerState, Tag, E: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    source: SourceNode<'_>,
    name: &'static str,
    contract: SourceContract,
    decode_state: DecodeState,
    decode: DecodeStep<DecodeState, Tag, E>,
    consumer_state: ConsumerState,
    consume: for<'payload> fn(
        &TypedFailureCapture,
        &mut ConsumerState,
        &Tag,
        BufferedSource<'payload>,
    ) -> ControlFlow<()>,
) -> Result<Projection, TaggedSourceError<E>> {
    if crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let projection = |source| TaggedSourceError::Projection { source };
    match context.local_source_checkpoint().map_err(projection)? {
        Some(ControlFlow::Continue(())) => {
            let receiving_bytes = crate::checked_workspace_size(
                0,
                &[
                    size_of::<(
                        &SourceContext<'_>,
                        &TypedFailureCapture,
                        SourceNode<'_>,
                        &'static str,
                        SourceContract,
                    )>(),
                    size_of::<TagSelection<Tag>>(),
                    size_of::<Result<ControlFlow<(), Projection>, TaggedSourceError<E>>>(),
                ],
            )
            .map_err(projection)?;
            let projected = context.with_local_scratch(
                receiving_bytes,
                || {
                    // The tag stays admitted while each callback has its own local phase.
                    let mut selection = TagSelection::new(name);
                    let ControlFlow::Continue(tag) =
                        super::staged_tagged_source::select_tag_locally(
                            context,
                            capture,
                            source,
                            name,
                            contract,
                            &mut selection,
                            || {
                                decoder(Decoder {
                                    state: decode_state,
                                    decode,
                                })
                            },
                        )?
                    else {
                        return Ok(Projection::Stopped);
                    };
                    super::staged_tagged_source::deliver_tagged_locally(
                        context,
                        capture,
                        source,
                        name,
                        tag,
                        || {
                            consumer(Consumer {
                                state: consumer_state,
                                capture,
                                consume,
                            })
                        },
                    )
                },
                projection,
            )?;
            return Ok(match projected {
                ControlFlow::Continue(projected) => projected,
                ControlFlow::Break(()) => Projection::Stopped,
            });
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let bytes = frame_bytes(
        decoder::<DecodeState, Tag, E>,
        consumer::<ConsumerState, Tag>,
    );
    let frame = context.reserve(1, u64::try_from(bytes).unwrap_or(u64::MAX));
    if crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(|source| TaggedSourceError::Projection {
        source: source.into(),
    })?;
    let mut consumer_input = Some(Consumer {
        state: consumer_state,
        capture,
        consume,
    });
    let mut decoder_input = Some(Decoder {
        state: decode_state,
        decode,
    });
    let decoded = ProtocolSlot::new_checked_in_with_handoff(
        context,
        &mut decoder_input,
        decoder::<DecodeState, Tag, E>,
    );
    let ControlFlow::Continue(mut decoded) = select_slot_result(capture, decoded)? else {
        return Ok(Projection::Stopped);
    };
    let consumed = ProtocolSlot::new_checked_in_with_handoff(
        context,
        &mut consumer_input,
        consumer::<ConsumerState, Tag>,
    );
    let ControlFlow::Continue(mut consumed) = select_slot_result(capture, consumed)? else {
        return Ok(Projection::Stopped);
    };
    // The slots own both callbacks by now. End construction custody before the
    // tag walk, which can itself enter a complete nested model.
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<(
                &SourceContext<'_>,
                &TypedFailureCapture,
                SourceNode<'_>,
                &'static str,
                SourceContract,
            )>(),
            size_of::<crate::traversal::root_scope::RootScope>(),
            size_of::<Option<TagAcquisition<'_, Tag>>>(),
            size_of::<&mut dyn FnMut(&dyn SourceValue) -> Result<ControlFlow<(), Tag>, E>>(),
            size_of::<Result<Projection, TaggedSourceError<E>>>(),
            size_of::<Result<Projection, TaggedSourceError<E>>>(),
            size_of::<Result<ControlFlow<()>, Located>>(),
            size_of::<ScratchGrant<'_>>(),
        ],
    )
    .map_err(crate::traversal::root_scope::record_located);
    let admitted = bytes.and_then(|bytes| {
        context
            .reserve(1, bytes)
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()))
    });
    if select_slot_result::<E, ()>(capture, crate::traversal::projection_checkpoint_located())?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let ControlFlow::Continue(acquisition_frame) =
        select_slot_result(capture, admitted.map(ControlFlow::Continue))?
    else {
        return Ok(Projection::Stopped);
    };
    drop(frame);
    if select_slot_result::<E, ()>(capture, crate::traversal::projection_checkpoint_located())?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }

    let mut selection = None;
    let projected = super::staged_tagged_source::select_tag_admitted(
        context,
        capture,
        source,
        name,
        contract,
        &mut decoded.slot.value,
        &mut selection,
    );
    let projected = super::staged_tagged_source::select_tagged_result(capture, projected)?;
    let Some(selected) = selection
        .as_ref()
        .filter(|_| projected == Projection::Completed)
    else {
        drop(consumed);
        drop(decoded);
        drop(selection);
        drop(acquisition_frame);
        return select_slot_result::<E, ()>(
            capture,
            crate::traversal::projection_checkpoint_located(),
        )
        .map(|_| Projection::Stopped);
    };
    drop(decoded);
    if select_slot_result::<E, ()>(capture, crate::traversal::projection_checkpoint_located())?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }

    // The selected tag covers its own storage through the payload delivery.
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<(
                &SourceContext<'_>,
                &TypedFailureCapture,
                SourceNode<'_>,
                &'static str,
            )>(),
            size_of::<Option<ScratchGrant<'_>>>(),
            size_of::<crate::traversal::root_scope::RootScope>(),
            size_of::<Option<TagAcquisition<'_, Tag>>>() - size_of::<TagAcquisition<'_, Tag>>(),
            size_of::<&TagAcquisition<'_, Tag>>(),
            size_of::<&Tag>(),
            size_of::<
                &mut dyn for<'payload> FnMut(&Tag, BufferedSource<'payload>) -> ControlFlow<()>,
            >(),
            size_of::<Result<&Tag, TaggedSourceError<E>>>(),
            size_of::<Result<Projection, TaggedSourceError<E>>>(),
            size_of::<Result<ControlFlow<()>, Located>>(),
            size_of::<ScratchGrant<'_>>(),
        ],
    )
    .map_err(crate::traversal::root_scope::record_located);
    let delivery_frame = bytes.and_then(|bytes| {
        context
            .reserve(1, bytes)
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()))
    });
    if select_slot_result::<E, ()>(capture, crate::traversal::projection_checkpoint_located())?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let ControlFlow::Continue(delivery_frame) =
        select_slot_result(capture, delivery_frame.map(ControlFlow::Continue))?
    else {
        return Ok(Projection::Stopped);
    };
    drop(acquisition_frame);
    if select_slot_result::<E, ()>(capture, crate::traversal::projection_checkpoint_located())?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let outcome = super::staged_tagged_source::deliver_tagged_admitted(
        context,
        capture,
        source,
        name,
        selected.finish::<E>()?,
        &mut consumed.slot.value,
    );
    let outcome = super::staged_tagged_source::select_tagged_result(capture, outcome);
    drop(consumed);
    drop(selection);
    drop(delivery_frame);
    if outcome.is_ok()
        && select_slot_result::<E, ()>(capture, crate::traversal::projection_checkpoint_located())?
            .is_break()
    {
        return Ok(Projection::Stopped);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible};

    use super::*;
    use crate::source::test_support::{LimitedScratchAccount, StoppingScratchAccount};
    use crate::{
        SourceObjectProvider, SourcePosition, SourceProvider, SourceVisitor,
        TypedFailureBoundaryError, WireText,
    };

    #[derive(Debug, Default)]
    struct Provider(Cell<usize>);
    impl SourceProvider for Provider {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("tag decoder does not project the value")
        }
    }
    impl SourceObjectProvider for Provider {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(WireText::Utf8("kind"), SourcePosition::new(0))
        }
    }
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn decode(
        calls: &mut &Cell<usize>,
        _: &dyn SourceValue,
    ) -> Result<ControlFlow<(), usize>, Infallible> {
        calls.set(calls.get() + 1);
        Ok(ControlFlow::Continue(0))
    }
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature of the callback it stands for"
    )]
    fn consume(
        _: &TypedFailureCapture,
        calls: &mut &Cell<usize>,
        _: &usize,
        _: BufferedSource<'_>,
    ) -> ControlFlow<()> {
        calls.set(calls.get() + 1);
        ControlFlow::Continue(())
    }

    #[test]
    fn a_stopped_consumer_handoff_drops_the_resident_decoder_first() {
        const ADMISSIONS_BEFORE_CONSUMER_HANDOFF: usize = 4;

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Callback {
            Decoder,
            Consumer,
        }

        struct TraceOnDrop<'test> {
            callback: Callback,
            trace: &'test Cell<[Option<Callback>; 2]>,
        }

        impl Drop for TraceOnDrop<'_> {
            fn drop(&mut self) {
                let [first, second] = self.trace.get();
                assert!(second.is_none());
                if first.is_some() {
                    self.trace.set([first, Some(self.callback)]);
                } else {
                    self.trace.set([Some(self.callback), None]);
                }
            }
        }

        for refused in [false, true] {
            let trace = Cell::new([None; 2]);
            let provider = Provider::default();
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = StoppingScratchAccount::new(capture, refused);
                let context = SourceContext::charged(&account);
                let flow = crate::source_object_root(&provider, &mut |node| {
                    account.arm_after(ADMISSIONS_BEFORE_CONSUMER_HANDOFF);
                    let result = with_buffered_tagged_source_with_state_in(
                        &context,
                        capture,
                        BufferedSource::new(node),
                        "kind",
                        TraceOnDrop {
                            callback: Callback::Decoder,
                            trace: &trace,
                        },
                        |_, _| -> Result<ControlFlow<(), usize>, Infallible> {
                            panic!("the decoder runs after the consumer handoff stops")
                        },
                        TraceOnDrop {
                            callback: Callback::Consumer,
                            trace: &trace,
                        },
                        |_, _, _, _| panic!("the consumer runs after its handoff stops"),
                    );
                    assert!(matches!(result, Ok(Projection::Stopped)));
                    ControlFlow::Break(())
                });
                assert!(flow.is_break());
                assert_eq!(account.retained(), 0);
                assert_eq!(provider.0.get(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(matches!(
                outcome,
                Err(TypedFailureBoundaryError::Operation(_))
            ));
            assert_eq!(
                trace.get(),
                [Some(Callback::Decoder), Some(Callback::Consumer)]
            );
        }
    }

    #[test]
    fn raw_tag_decoder_retires_before_delivery_and_keeps_the_first_refusal() {
        struct DecodeState<'test> {
            dropped: &'test Cell<bool>,
            fail_decode: bool,
            stop_decode: bool,
            fail_release: bool,
        }

        impl Drop for DecodeState<'_> {
            fn drop(&mut self) {
                self.dropped.set(true);
                if self.fail_release {
                    crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                }
            }
        }

        for (fail_decode, stop_decode, fail_release) in [
            (false, false, false),
            (false, false, true),
            (true, false, true),
            (false, true, true),
        ] {
            let account = LimitedScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let provider = Provider::default();
            let dropped = Cell::new(false);
            let delivered = Cell::new(false);
            let flow = crate::source_object_root(&provider, &mut |node| {
                let outcome = crate::with_typed_failure_scope(|capture| {
                    with_buffered_tagged_source_with_state_in(
                        &context,
                        capture,
                        BufferedSource::new(node),
                        "kind",
                        DecodeState {
                            dropped: &dropped,
                            fail_decode,
                            stop_decode,
                            fail_release,
                        },
                        |state, _| {
                            assert!(!state.dropped.get());
                            if state.fail_decode {
                                return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                            }
                            if state.stop_decode {
                                return Ok(ControlFlow::Break(()));
                            }
                            Ok(ControlFlow::Continue([13_u8; 384]))
                        },
                        (&dropped, &delivered),
                        |_, (dropped, delivered), tag, _| {
                            assert!(dropped.get(), "decoder must retire before payload delivery");
                            assert_eq!(*tag, [13; 384]);
                            delivered.set(true);
                            ControlFlow::Continue(())
                        },
                    )
                });
                match (fail_decode, fail_release, outcome) {
                    (false, false, Ok(Projection::Completed)) => assert!(delivered.get()),
                    (
                        false,
                        true,
                        Err(TypedFailureBoundaryError::Operation(TaggedSourceError::Projection {
                            source: crate::ProjectionError::ZeroRoot,
                        })),
                    ) => assert!(!delivered.get()),
                    (
                        true,
                        true,
                        Err(TypedFailureBoundaryError::Operation(TaggedSourceError::Tag {
                            source,
                        })),
                    ) if source.kind() == std::io::ErrorKind::InvalidData => {
                        assert!(!delivered.get());
                    }
                    (_, _, other) => panic!("unexpected tagged outcome: {other:?}"),
                }
                assert!(dropped.get());
                assert_eq!(account.retained(), 32);
                ControlFlow::Continue(())
            });
            assert!(flow.is_continue());
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn local_tagged_payload_classifies_a_stop_before_delivery() {
        #[derive(Debug)]
        struct Account(Cell<Option<usize>>);

        impl crate::ScratchAccount for Account {
            fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
                Some(match self.0.get() {
                    Some(0) => ControlFlow::Break(()),
                    Some(remaining) => {
                        self.0.set(Some(remaining - 1));
                        ControlFlow::Continue(())
                    }
                    None => ControlFlow::Continue(()),
                })
            }

            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }

            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {}

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        for allowed in [0, 1] {
            let _root = crate::traversal::root_scope::RootScope::enter();
            let account = Account(Cell::new(None));
            let context = SourceContext::charged(&account);
            let provider = Provider::default();
            let object = crate::SourceObject::new(&provider);
            let capture = TypedFailureCapture::new();
            let result =
                super::super::staged_tagged_source::deliver_tagged_locally::<_, Infallible, _, _>(
                    &context,
                    &capture,
                    SourceNode::Object(&object),
                    "kind",
                    &0,
                    || {
                        account.0.set(Some(allowed));
                        |_: &usize, _: BufferedSource<'_>| {
                            panic!("payload delivery followed a producer stop")
                        }
                    },
                );
            assert!(matches!(
                result,
                Err(TaggedSourceError::Projection {
                    source: crate::ProjectionError::ProducerStopped,
                })
            ));
            assert_eq!(provider.0.get(), 0);
        }
    }

    use crate::{
        BufferedAcquisitionError, BufferedSourceError, ReleaseToken, ScratchAccount,
        SourceScratchReceipt,
    };

    #[derive(Debug)]
    struct LocalAccount;
    impl ScratchAccount for LocalAccount {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }

        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {}

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[derive(Debug, Default)]
    struct RawProvider(Cell<usize>);
    impl SourceProvider for RawProvider {
        fn visit_buffered_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            self.0.set(self.0.get() + 1);
            if self.0.get() == 1 {
                Ok(visitor(SourceNode::Null))
            } else {
                Err(BufferedAcquisitionError::Unavailable { position }.into())
            }
        }

        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("expected buffered acquisition")
        }
    }
    impl SourceObjectProvider for RawProvider {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("kind"), SourcePosition::new(0))?;
            visitor(WireText::Utf8("ordinary"), SourcePosition::new(1))
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature of the callback it stands for"
    )]
    fn replay(
        _: &TypedFailureCapture,
        failure: &mut &Cell<Option<BufferedSourceError>>,
        _: &usize,
        payload: BufferedSource<'_>,
    ) -> ControlFlow<()> {
        let SourceNode::Object(object) = payload.node() else {
            panic!("expected tagged object");
        };
        object.visit_source_members(&mut |_, source| {
            failure.set(
                source
                    .visit_buffered_source_root(&mut |_| panic!("second acquisition refused"))
                    .err(),
            );
            ControlFlow::Break(())
        })
    }

    #[test]
    fn tagged_payload_reacquires_raw_sources_and_preserves_their_later_refusal() {
        let account = LocalAccount;
        let context = SourceContext::charged(&account);
        let provider = RawProvider::default();
        let result = crate::source_object_root(&provider, &mut |node| {
            let failure = Cell::new(None);
            let projected = crate::with_typed_failure_scope(|capture| {
                with_buffered_tagged_source_with_state_in(
                    &context,
                    capture,
                    BufferedSource::new(node),
                    "kind",
                    &Cell::new(0),
                    decode,
                    &failure,
                    replay,
                )
            });
            let expected =
                BufferedSourceError::Acquisition(BufferedAcquisitionError::Unavailable {
                    position: SourcePosition::new(1),
                });
            assert_eq!(failure.get(), Some(expected));
            match projected {
                Err(TypedFailureBoundaryError::Operation(TaggedSourceError::Acquisition {
                    source,
                })) => {
                    assert_eq!(source, expected);
                }
                Err(TypedFailureBoundaryError::Operation(TaggedSourceError::Projection {
                    source,
                })) => {
                    assert_eq!(source, crate::ProjectionError::from(expected));
                }
                other => panic!("original second acquisition refusal required: {other:?}"),
            }
            ControlFlow::Continue(())
        });
        assert!(result.is_continue());
        assert_eq!(provider.0.get(), 2);
    }

    #[test]
    fn original_account_admits_callback_slots_before_tag_or_consumer_effects() {
        let bytes = frame_bytes(
            decoder::<&Cell<usize>, usize, Infallible>,
            consumer::<&Cell<usize>, usize>,
        ) as u64;
        let caller_bytes = (size_of::<TypedFailureCapture>()
            + 2 * size_of::<&Cell<usize>>()
            + size_of::<
                fn(
                    &mut &Cell<usize>,
                    &dyn SourceValue,
                ) -> Result<ControlFlow<(), usize>, Infallible>,
            >()
            + size_of::<
                for<'source> fn(
                    &TypedFailureCapture,
                    &mut &Cell<usize>,
                    &usize,
                    BufferedSource<'source>,
                ) -> ControlFlow<()>,
            >()
            + size_of::<Result<Projection, TaggedSourceError<Infallible>>>())
            as u64;
        for limit in [32 + caller_bytes + bytes - 1, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let caller = context.reserve(1, caller_bytes).unwrap();
            let provider = Provider::default();
            let decoded = Cell::new(0);
            let delivered = Cell::new(0);
            let flow = crate::source_object_root(&provider, &mut |node| {
                let source = BufferedSource::new(node);
                let outcome = crate::with_typed_failure_scope(|capture| {
                    with_buffered_tagged_source_with_state_in(
                        &context, capture, source, "kind", &decoded, decode, &delivered, consume,
                    )
                });
                if limit == u64::MAX {
                    assert!(matches!(outcome, Ok(Projection::Completed)));
                    assert_eq!(decoded.get(), 1);
                    assert_eq!(delivered.get(), 1);
                } else {
                    assert!(matches!(
                        outcome,
                        Err(TypedFailureBoundaryError::Operation(
                            TaggedSourceError::Projection {
                                source: crate::ProjectionError::Scratch(ScratchRefusal)
                            }
                        ))
                    ));
                    assert_eq!(provider.0.get(), 0);
                    assert_eq!(decoded.get(), 0);
                    assert_eq!(delivered.get(), 0);
                }
                ControlFlow::Continue(())
            });
            assert!(flow.is_continue());
            assert_eq!(account.retained(), 32 + caller_bytes);
            drop(caller);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn each_tagged_handoff_and_slot_stop_precedes_provider_effects() {
        const FRAME_ATTEMPTS: usize = 1;
        const CALLBACK_ROLES: usize = 2;
        const ATTEMPTS_PER_CALLBACK: usize = 3;
        const ACQUISITION_ATTEMPTS: usize = 1;

        let attempts =
            FRAME_ATTEMPTS + CALLBACK_ROLES * ATTEMPTS_PER_CALLBACK + ACQUISITION_ATTEMPTS;
        for request in 0..attempts {
            for refused in [false, true] {
                let boundary = crate::with_typed_failure_scope(|capture| {
                    let account = StoppingScratchAccount::new(capture, refused);
                    let context = SourceContext::charged(&account);
                    let sibling = context.reserve(1, 1).unwrap();
                    let caller_bytes = size_of::<TypedFailureCapture>()
                        + size_of::<&Cell<usize>>()
                        + size_of::<&Cell<usize>>()
                        + size_of::<&SourceContext<'_>>()
                        + size_of::<&TypedFailureCapture>()
                        + size_of::<SourceNode<'_>>()
                        + size_of::<&'static str>()
                        + size_of::<SourceContract>()
                        + size_of::<
                            fn(
                                &mut &Cell<usize>,
                                &dyn SourceValue,
                            )
                                -> Result<ControlFlow<(), usize>, Infallible>,
                        >()
                        + size_of::<
                            for<'source> fn(
                                &TypedFailureCapture,
                                &mut &Cell<usize>,
                                &usize,
                                BufferedSource<'source>,
                            ) -> ControlFlow<()>,
                        >()
                        + size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>()
                        + size_of::<ScratchGrant<'_>>()
                        + size_of::<Result<Projection, TaggedSourceError<Infallible>>>();
                    let caller = context.reserve(1, caller_bytes as u64).unwrap();
                    let provider = Provider::default();
                    let decoded = Cell::new(0);
                    let delivered = Cell::new(0);
                    let flow = crate::source_object_root(&provider, &mut |node| {
                        let source = BufferedSource::new(node);
                        account.arm_after(request);
                        let result = with_buffered_tagged_source_with_state_in(
                            &context, capture, source, "kind", &decoded, decode, &delivered,
                            consume,
                        );
                        assert!(matches!(result, Ok(Projection::Stopped)));
                        assert!(capture.owns_stop());
                        assert_eq!(provider.0.get(), 0);
                        assert_eq!(decoded.get(), 0);
                        assert_eq!(delivered.get(), 0);
                        ControlFlow::Break(())
                    });
                    assert!(flow.is_break());
                    drop(caller);
                    drop(sibling);
                    assert_eq!(account.retained(), 0);
                    Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                });
                assert!(
                    matches!(boundary, Err(TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
                );
            }
        }
    }
}
