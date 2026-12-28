use crate::codec::stored_root::StoredMemberContext;

use std::{convert::Infallible, error::Error, marker::PhantomData, ops::ControlFlow};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    ModelOperation, ModelProjectionError, Projection, ProjectionError, SourceContext, SourceModel,
    SourceNode, SourcePosition, WireValue, checked_workspace_size, model_projection_checkpoint,
    projection_checkpoint,
};

use super::StoredRootFlow;
use super::declared_root::{DeclaredLayout, parse_declared};
use super::value::{declared_positions, ordered_positions};
use super::{
    CanonicalStoredMembers, CanonicalStoredRoot, CompareSink, EmissionError, EmissionMode,
    ModelSourceError, SourceDocument, StoredRootError, validate_document_checked,
};
use crate::codec::emission::{
    CheckedEmissionRepresentation, declared_member_workspace_bytes, emit_declared_member_name,
    emit_scoped_checked_in_reply, emit_scoped_checked_with_context,
};
use crate::codec::{CheckedEmissionError, EmissionSink, SourceError};

/// A stored model with a fixed canonical object envelope and independently emitted fields.
/// The complete source model still validates cross-field invariants before the comparison.
pub trait CheckedStoredObjectModel<const N: usize>: SourceModel {
    /// All canonical member names in ascending UTF-16 order.
    const MEMBERS: [&'static str; N];

    /// Whether the complete ordered layout can validate its fields independently.
    const VALIDATE_DECLARED_MEMBERS: bool = false;

    /// Validates the complete declaration in the original member order, then checks the
    /// root's cross-field invariants. The supplied members have exactly the declared names.
    ///
    /// # Errors
    /// Original source, admission, checkpoint or model refusal.
    fn validate_declared_model<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        document: &SourceDocument<'_, '_, '_, A, C>,
        _: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    ) -> Result<Projection, ModelSourceError<A::Error, Self::Error, Infallible, C>>
    where
        Self: Sized,
    {
        Self::validate_stored_model(document)
    }

    /// Whether an already validated nested object can use its detached members for emission.
    ///
    /// An accepted layout must emit each present field and omit each absent field. A refusal
    /// selects the whole model before any bytes are emitted.
    ///
    /// # Errors
    /// Original source, admission or checkpoint refusal during layout inspection.
    fn accepts_declared_layout<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        _: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>> {
        Ok(ControlFlow::Continue(false))
    }

    /// Validates the complete model before independent member comparison.
    ///
    /// # Errors
    /// Original source, admission, checkpoint or model refusal.
    fn validate_stored_model<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        document: &SourceDocument<'_, '_, '_, A, C>,
    ) -> Result<Projection, ModelSourceError<A::Error, Self::Error, Infallible, C>>
    where
        Self: Sized,
    {
        document.with_model_context::<Self, Infallible>(&mut |_, _| Ok(ControlFlow::Continue(())))
    }

    /// Emits one field at its original position. At the root, `None` selects the complete
    /// comparison. Nested models commit to emitting every present field in an accepted layout.
    ///
    /// # Errors
    /// Original source, admission, checkpoint or emission refusal.
    fn emit_member<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Self::Error, C>>;
}

type CheckedFieldValue<A, D, C, V> =
    Result<ControlFlow<(), V>, ModelSourceError<A, D, Infallible, C>>;

impl<A: ResourceAdmission + ?Sized, const N: usize, C: Error + 'static>
    CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>
{
    /// Uses a complete literal from the checked document or the original typed field reader.
    pub(super) fn read_literal_field<Member, Domain>(
        &self,
        index: usize,
        offset: usize,
        frame: &mut MemoryReservation<'_, '_, A>,
        map_domain: fn(Member::Error) -> Domain,
        workspace: usize,
        read: super::element::ReadLiteral<Member>,
    ) -> CheckedFieldValue<A::Error, Domain, C, Member>
    where
        Member: precision_wire_model::SourceConstruction<Value = Member> + Copy,
        Domain: Error + 'static,
    {
        if model_projection_checkpoint::<Domain>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(position) = self.positions.get(index)
            && let Some(source) = self.document.bytes.get(position.value()..)
            && source.first() == Some(&b'"')
        {
            let checking = super::element::member_authority_bytes::<Member, A, C>()
                + size_of::<Option<Member>>();
            let input = size_of::<(&[u8], super::element::ReadLiteral<Member>)>();
            let reading = workspace + input;
            let setup = size_of::<Result<(), A::Error>>()
                + size_of::<Result<ControlFlow<()>, ModelProjectionError<Domain>>>()
                + input;
            let phase = reading.max(checking).max(setup);
            let receiving = size_of::<CheckedFieldValue<A::Error, Domain, C, Option<Member>>>();
            let bytes = checked_workspace_size(
                0,
                &[
                    phase,
                    size_of::<(
                        SourcePosition,
                        &Self,
                        &mut MemoryReservation<'_, '_, A>,
                        fn(Member::Error) -> Domain,
                    )>(),
                ],
            )
            .map_err(ModelProjectionError::<Domain>::from)?
            .saturating_sub(receiving as u64);
            let admission = frame.grow(bytes);
            let acquired = admission.is_ok();
            let selected = (|| -> CheckedFieldValue<A::Error, Domain, C, Option<Member>> {
                if model_projection_checkpoint::<Domain>()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                admission.map_err(|source| ModelSourceError::Source {
                    source: SourceError::Admission {
                        offset: position.value(),
                        source,
                    },
                })?;
                let value = read(source).map(|(value, _)| value);
                if model_projection_checkpoint::<Domain>()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                if value.is_some()
                    && super::element::check_member_authority::<Member, A, C>(
                        self.document,
                        position.value(),
                    )
                    .map_err(|source| source.map_domain(map_domain))?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                Ok(ControlFlow::Continue(value))
            })();
            if acquired {
                let released = frame.shrink(bytes);
                debug_assert!(released);
            }
            match selected? {
                ControlFlow::Continue(Some(value)) => {
                    if model_projection_checkpoint::<Domain>()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    return Ok(ControlFlow::Continue(value));
                }
                ControlFlow::Continue(None) => {}
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            }
        }
        self.read_checked_field::<Member, _, _>(index, offset, map_domain, Member::construct_direct)
    }

    /// Reads a required field once and retains its value until the original source completes.
    pub(super) fn read_checked_field<Member: SourceModel, Domain: Error + 'static, Value: Copy>(
        &self,
        index: usize,
        offset: usize,
        map_domain: fn(Member::Error) -> Domain,
        read: impl Fn(
            &ModelOperation<'_, '_, '_, Member::Error>,
            SourceNode<'_>,
        ) -> Result<ControlFlow<(), Value>, Member::Error>,
    ) -> CheckedFieldValue<A::Error, Domain, C, Value> {
        type Replay<A, D, C> = Result<Projection, ModelSourceError<A, D, Infallible, C>>;
        if model_projection_checkpoint::<Domain>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
        let adapting = size_of::<Result<ControlFlow<(), Value>, Member::Error>>()
            + size_of::<&mut Option<Value>>()
            + size_of_val(&&read);
        let replaying = size_of::<Replay<A::Error, Member::Error, C>>();
        let mapping =
            size_of::<CheckedFieldValue<A::Error, Domain, C, Value>>() + size_of::<Member::Error>();
        // The returned model verdict consumes the visitor and its adapter.
        // Keep the selected value through that verdict, then transfer the
        // original failure straight into the field's final result.
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Option<Value>>(),
                size_of_val(&read),
                size_of::<fn(Member::Error) -> Domain>(),
                size_of::<Option<SourcePosition>>(),
                adapting.max(replaying).max(mapping),
            ],
        )
        .map_err(ModelProjectionError::<Domain>::from)?;
        let frame = self.memory().reserve(bytes);
        if model_projection_checkpoint::<Domain>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        let position = self.positions.get(index).ok_or(ModelSourceError::Source {
            source: SourceError::UnreportedTypedFailure,
        })?;
        let mut result = None;
        let projected = self.document.with_member_verdict::<Member>(
            position,
            self.context.depth(),
            None,
            &mut |operation, source| {
                let ControlFlow::Continue(checked) = read(operation, source)? else {
                    return Ok(Projection::Stopped);
                };
                result = Some(checked);
                Ok(Projection::Completed)
            },
            None,
        );
        match projected {
            Ok(Projection::Completed) => {
                result
                    .map(ControlFlow::Continue)
                    .ok_or(ModelSourceError::Source {
                        source: SourceError::UnreportedTypedFailure,
                    })
            }
            Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
            Err(error) => Err(error.map_domain(map_domain)),
        }
    }

    /// Validates one declared field through its original source and typed checkpoint.
    ///
    /// An absent field returns `None`.
    ///
    /// # Errors
    /// Original replay, admission, checkpoint or model refusal.
    pub fn validate_checked_field<Member: SourceModel, Domain: Error + 'static>(
        &self,
        index: usize,
        map_domain: fn(Member::Error) -> Domain,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Domain, Infallible, C>> {
        type Reply<A, D, C> = Result<Option<Projection>, ModelSourceError<A, D, Infallible, C>>;
        if projection_checkpoint()
            .map_err(ModelProjectionError::<Domain>::from)?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let replay = size_of::<Reply<A::Error, Member::Error, C>>();
        let mapping = size_of::<Reply<A::Error, Domain, C>>() + size_of::<Member::Error>();
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                replay.max(mapping),
                size_of::<fn(Member::Error) -> Domain>(),
                size_of::<SourcePosition>(),
            ],
        )
        .map_err(ModelProjectionError::<Domain>::from)?;
        let frame = self.memory().reserve(bytes);
        if projection_checkpoint()
            .map_err(ModelProjectionError::<Domain>::from)?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let _frame = frame.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission {
                offset: position.value(),
                source,
            },
        })?;
        self.replay::<Member, Infallible>(index, &mut |_, _| Ok(ControlFlow::Continue(())))
            .map_err(|source| source.map_domain(map_domain))
    }

    /// Tests the exact JSON spelling of a string reached from a selected field.
    ///
    /// This is a layout predicate for previously validated data.
    ///
    /// # Errors
    /// Original source, admission or checkpoint refusal during inspection.
    pub fn has_literal_text(
        &self,
        index: usize,
        path: &[&str],
        expected: &str,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>> {
        let Some(position) = self.positions.get(index) else {
            return Ok(ControlFlow::Continue(false));
        };
        Ok(self
            .document
            .object_member_span_at(position.value(), path)?
            .map_continue(|span| {
                span.and_then(|span| self.document.bytes.get(span))
                    .and_then(|bytes| bytes.strip_prefix(b"\"")?.strip_suffix(b"\""))
                    == Some(expected.as_bytes())
            }))
    }

    /// Tests for the exact empty-array spelling of an already validated member.
    #[must_use]
    pub fn is_empty_array(&self, index: usize) -> bool {
        self.positions
            .get(index)
            .and_then(|position| self.document.bytes.get(position.value()..))
            .is_some_and(|bytes| bytes.starts_with(b"[]"))
    }

    /// Emits a previously validated nested object as independent typed members.
    ///
    /// Missing declared fields are omitted. Only the model knows which defaults and
    /// normalizations allow this layout. Other layouts use the whole model.
    ///
    /// # Errors
    /// Original replay, admission, checkpoint, model or emission refusal.
    pub fn emit_checked_object<Member: CheckedStoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Member::Error, C>> {
        if projection_checkpoint()
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        if self.document.bytes.get(offset) != Some(&b'{')
            || !super::in_canonical_order(&Member::MEMBERS)
        {
            return self.emit_checked_field::<Member, _>(index, mode, sink, |source| source);
        }
        let bytes = declared_member_workspace_bytes()
            .and_then(|bytes| {
                precision_wire_model::checked_workspace_size(
                    bytes,
                    &[
                        size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, M, C>>(),
                        size_of::<super::StoredPositions<M>>(),
                        size_of::<MemoryReservation<'_, '_, A>>(),
                        size_of::<
                            Result<
                                ControlFlow<(), Option<super::StoredPositions<M>>>,
                                SourceError<A::Error, Infallible, C>,
                            >,
                        >(),
                        size_of::<
                            Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>,
                        >(),
                        size_of::<
                            Result<Option<Projection>, StoredRootError<A::Error, Member::Error, C>>,
                        >(),
                        size_of::<Result<bool, CheckedEmissionError<A::Error, C>>>(),
                        size_of::<&mut dyn EmissionSink>(),
                    ],
                )
            })
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?;
        let frame = self.memory().reserve(bytes);
        if projection_checkpoint()
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let frame = frame.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission { offset, source },
        })?;
        let ControlFlow::Continue(positions) =
            ordered_positions(self.document, offset, &Member::MEMBERS)
                .map_err(|source| StoredRootError::ReplaySource { source })?
        else {
            return Ok(Some(Projection::Stopped));
        };
        if let Some(positions) = positions {
            let members = CanonicalStoredMembers {
                document: self.document,
                positions: &positions,
                context: StoredMemberContext::new(self.context.depth() + 1, false),
            };
            match Member::accepts_declared_layout(&members)
                .map_err(|source| StoredRootError::ReplaySource { source })?
            {
                ControlFlow::Break(()) => return Ok(Some(Projection::Stopped)),
                ControlFlow::Continue(true) => {
                    return emit_object::<Member, A, C, M>(&members, mode, sink)?.map_or_else(
                        || {
                            Err(StoredRootError::Emission {
                                source: EmissionError::ReplayChanged,
                            })
                        },
                        |projected| Ok(Some(projected)),
                    );
                }
                ControlFlow::Continue(false) => {}
            }
        }
        drop(frame);
        self.emit_checked_field::<Member, _>(index, mode, sink, |source| source)
    }

    /// Emits a previously validated member using its original account and checkpoint.
    ///
    /// # Errors
    /// Original replay, admission, checkpoint or emission refusal.
    pub fn emit_checked_field<Member: SourceModel, Domain: Error + 'static>(
        &self,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        map_domain: fn(Member::Error) -> Domain,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
        self.emit_replayed_field::<Member, _>(index, mode, sink, 0, |source| {
            StoredRootError::Model {
                source: map_domain(source),
            }
        })
    }

    /// Compares a value retained from this immutable member's checked declaration.
    pub(super) fn emit_validated_field<Member: SourceModel + WireValue, Domain: Error + 'static>(
        &self,
        index: usize,
        value: &Member,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        map_domain: fn(Member::Error) -> Domain,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
        self.emit_validated_member::<Member, Domain, Member>(
            index, value, mode, sink, map_domain, 0,
        )
    }

    /// Replays the original typed member before emitting its checked representation.
    pub(super) fn emit_validated_member<
        Member: SourceModel,
        Domain: Error + 'static,
        Representation: CheckedEmissionRepresentation + ?Sized,
    >(
        &self,
        index: usize,
        value: &Representation,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        map_domain: fn(Member::Error) -> Domain,
        name_workspace: u64,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
        self.emit_validated_member_in::<Member, Domain, Representation, false>(
            index,
            value,
            mode,
            sink,
            map_domain,
            ("", name_workspace),
        )
    }

    /// Rechecks the selected enum label through the original text producer.
    pub(super) fn emit_validated_label<
        Member: SourceModel,
        Domain: Error + 'static,
        Representation: CheckedEmissionRepresentation + ?Sized,
    >(
        &self,
        index: usize,
        value: &Representation,
        label: &'static str,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        map_domain: fn(Member::Error) -> Domain,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
        self.emit_validated_member_in::<Member, Domain, Representation, true>(
            index,
            value,
            mode,
            sink,
            map_domain,
            (label, 0),
        )
    }

    #[expect(
        clippy::expect_used,
        reason = "a failed emission stores its cause before it returns"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn emit_validated_member_in<
        Member: SourceModel,
        Domain: Error + 'static,
        Representation: CheckedEmissionRepresentation + ?Sized,
        const RECHECK_LABEL: bool,
    >(
        &self,
        index: usize,
        value: &Representation,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        map_domain: fn(Member::Error) -> Domain,
        (label, name_workspace): (&'static str, u64),
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
        let replay_failure =
            |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
                source: source.into(),
            };
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let action_reply = size_of::<
            Result<
                ControlFlow<()>,
                ModelSourceError<A::Error, Member::Error, CheckedEmissionError<A::Error, C>, C>,
            >,
        >();
        let emitted = size_of::<Result<Option<Projection>, StoredRootError<A::Error, Domain, C>>>();
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                action_reply
                    .max(emitted)
                    .max(size_of::<Option<CheckedEmissionError<A::Error, C>>>()),
                size_of::<fn(Member::Error) -> Domain>(),
                size_of::<&SourceDocument<'_, '_, '_, A, C>>(),
                if RECHECK_LABEL { size_of::<&str>() } else { 0 },
            ],
        )
        .map_err(replay_failure)?;
        // The enclosing canonical comparison has consumed the member name.
        // Its admitted writer storage can hold this member's typed receipt.
        let frame = self.memory().reserve(bytes.saturating_sub(name_workspace));
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission {
                offset: self.document.span().start,
                source,
            },
        })?;
        let mut emit_value = |context: &SourceContext<'_>| {
            let projection = |source| {
                ModelSourceError::from(ModelProjectionError::<Member::Error>::from(source))
            };
            let mut emit = |vacant_reply| {
                let mut checkpoint = || self.document.checkpoint.map_or(Ok(()), |check| check());
                emit_scoped_checked_in_reply(
                    value,
                    mode,
                    sink,
                    self.memory(),
                    &mut checkpoint,
                    Some(*context),
                    vacant_reply,
                )
            };
            match context.local_source_checkpoint().map_err(projection)? {
                Some(ControlFlow::Continue(())) => {
                    emit(action_reply).map_err(|source| ModelSourceError::Visitor { source })
                }
                Some(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                None => {
                    type Projected =
                        Result<ControlFlow<()>, Option<precision_wire_model::ProjectionError>>;
                    type SourceReply = Result<
                        ControlFlow<(), ControlFlow<()>>,
                        Option<precision_wire_model::ProjectionError>,
                    >;
                    // The caller holds the wide sink failure. The independent
                    // source guard returns only a signal or a protocol refusal.
                    let mut failure = None;
                    let receive = &mut failure;
                    // Only the empty option tag is live before the sink returns.
                    let call = move || match emit(action_reply.saturating_sub(size_of::<u8>())) {
                        Ok(flow) => Ok(flow),
                        Err(source) => {
                            *receive = Some(source);
                            Err(None)
                        }
                    };
                    let checkpoint = size_of::<Option<ControlFlow<()>>>()
                        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>(
                        );
                    // The provider selects the callback error before its final check.
                    // Only a successful control signal can coexist with that check.
                    let admission = size_of::<Result<(), precision_wire_model::ScratchRefusal>>();
                    let reply = size_of::<Option<Projected>>()
                        .max(checkpoint)
                        .saturating_add(admission)
                        .max(size_of::<SourceReply>());
                    let bytes = checked_workspace_size(0, &[size_of_val(&call), reply])
                        .map_err(projection)?;
                    match context.with_local_scratch(bytes, call, Some) {
                        Ok(flow) => Ok(flow.continue_value().unwrap_or(ControlFlow::Break(()))),
                        Err(Some(source)) => Err(projection(source)),
                        // Keep a delivered sink failure ahead of release checks.
                        Err(None) => Err(ModelSourceError::Visitor {
                            source: failure.expect("the emitter stored the sink failure"),
                        }),
                    }
                }
            }
        };
        let projected = if RECHECK_LABEL {
            self.document
                .with_proved_member_text_reporting::<Member, _, _>(
                    position,
                    &mut frame,
                    |context, replay| {
                        let comparing = size_of::<Result<ControlFlow<(), bool>, ProjectionError>>();
                        let replayed =
                            replay(position, None, comparing as u64, &mut |text| match text
                                .try_equals_in(label, context)?
                            {
                                ControlFlow::Continue(true) => Ok(ControlFlow::Continue(())),
                                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
                                ControlFlow::Continue(false) => {
                                    Err(ProjectionError::UnreportedTypedFailure)
                                }
                            })
                            .map_err(|source| {
                                ModelSourceError::from(ModelProjectionError::<Member::Error>::from(
                                    source,
                                ))
                            })?;
                        if replayed.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        emit_value(context)
                    },
                )
        } else {
            self.document.with_proved_member_reporting::<Member, _, _>(
                position, &mut frame, 0, true, emit_value,
            )
        };
        map_replayed_field(
            projected.map(|flow| Some(Projection::from(flow))),
            |source| StoredRootError::Model {
                source: map_domain(source),
            },
        )
    }

    pub(super) fn emit_replayed_field<Member: SourceModel, Domain: Error + 'static>(
        &self,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        available_reply: usize,
        model_failure: impl FnOnce(Member::Error) -> StoredRootError<A::Error, Domain, C>,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
        let returned = size_of::<
            Result<
                Option<Projection>,
                ModelSourceError<A::Error, Member::Error, ReportedFieldEmission, C>,
            >,
        >();
        let reply = precision_wire_model::checked_workspace_size(
            0,
            &[
                returned,
                size_of::<Option<CheckedEmissionError<A::Error, C>>>(),
            ],
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
        let bytes = precision_wire_model::checked_workspace_size(
            reply.saturating_sub(available_reply as u64),
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<ModelProjectionError<Member::Error>>(),
                size_of::<&mut Option<CheckedEmissionError<A::Error, C>>>(),
                size_of_val(&model_failure),
            ],
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
        let frame = self.memory().reserve(bytes);
        match projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Some(Projection::Stopped)),
            Err(source) => {
                drop(frame);
                return Err(StoredRootError::ReplaySource {
                    source: source.into(),
                });
            }
        }
        let _frame = frame.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission {
                offset: self.document.span().start,
                source,
            },
        })?;
        let mut checkpoint = || self.document.checkpoint.map_or(Ok(()), |check| check());
        let mut emission_failure = None;
        // Only the first cause selected by replay becomes the field's error.
        // The consumer keeps its wide cause outside the model callback.
        let projected = self.replay_in_reply::<Member, ReportedFieldEmission>(
            index,
            returned,
            &mut |context, value| {
                emit_scoped_checked_with_context(
                    value,
                    mode,
                    sink,
                    self.memory(),
                    &mut checkpoint,
                    Some(*context),
                )
                .map_err(|source| {
                    if emission_failure.is_none() {
                        emission_failure = Some(source);
                    }
                    ReportedFieldEmission
                })
            },
        );
        let projected = projected.map_err(|error| match error {
            ModelSourceError::Source { source } => ModelSourceError::Source { source },
            ModelSourceError::Domain { source } => ModelSourceError::Domain { source },
            ModelSourceError::Visitor {
                source: ReportedFieldEmission,
            } => match emission_failure.take() {
                Some(source) => ModelSourceError::Visitor { source },
                None => ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                },
            },
        });
        map_replayed_field(projected, model_failure)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("checked field emission failed")]
struct ReportedFieldEmission;

fn map_replayed_field<
    A: Error + 'static,
    D: Error + 'static,
    M: Error + 'static,
    C: Error + 'static,
>(
    projected: super::MemberReplayOutcome<A, M, CheckedEmissionError<A, C>, C>,
    model_failure: impl FnOnce(M) -> StoredRootError<A, D, C>,
) -> Result<Option<Projection>, StoredRootError<A, D, C>> {
    match projected {
        Ok(projected) => Ok(projected),
        Err(ModelSourceError::Source { source }) => Err(StoredRootError::ReplaySource { source }),
        Err(ModelSourceError::Domain { source }) => Err(model_failure(source)),
        Err(ModelSourceError::Visitor {
            source: CheckedEmissionError::Emission(EmissionError::Mismatch),
        }) => Err(StoredRootError::NotCanonical),
        Err(ModelSourceError::Visitor { source }) => {
            Err(StoredRootError::CheckedEmission { source })
        }
    }
}

/// Opens a checked object after complete model validation and detached member comparison.
///
/// # Errors
/// Original lexical, model, admission, checkpoint, emission or canonicality refusal.
pub fn open_stored_object_checked<'source, 'workspace, 'resources, Root, A, C, const N: usize>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
) -> StoredRootFlow<
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>,
    A::Error,
    Root::Error,
    C,
>
where
    Root: CheckedStoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let parsed = if Root::VALIDATE_DECLARED_MEMBERS {
        parse_declared(bytes, memory, checkpoint, &Root::MEMBERS)
    } else {
        SourceDocument::parse_checked(bytes, memory, checkpoint)
            .map(|flow| flow.map_continue(|document| (document, None, None)))
    };
    let ControlFlow::Continue((document, layout, _document_memory)) =
        parsed.map_err(|source| StoredRootError::Source { source })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    finish_open::<Root, A, C, N, (), _>(
        document,
        mode,
        layout,
        checkpoint,
        |document, members, _, _| {
            Root::validate_declared_model(document, members).map(ControlFlow::from)
        },
        |members, _, _, (index, _), mode, sink| Root::emit_member(members, index, mode, sink),
        |row| Ok(ControlFlow::Continue(row)),
    )
}

pub(super) fn finish_open<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    C,
    const N: usize,
    Validated,
    Output,
>(
    document: SourceDocument<'source, 'workspace, 'resources, A, C>,
    mode: EmissionMode,
    layout: Option<DeclaredLayout<'workspace, 'resources, A, N>>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    validate_declared: impl FnOnce(
        &SourceDocument<'source, '_, '_, A, C>,
        &CanonicalStoredMembers<'_, 'source, '_, '_, A, N, C>,
        &mut Option<Validated>,
        &mut MemoryReservation<'_, '_, A>,
    ) -> Result<
        ControlFlow<()>,
        ModelSourceError<A::Error, Root::Error, Infallible, C>,
    >,
    emit_member: impl FnMut(
        &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
        &mut Option<Validated>,
        &mut MemoryReservation<'_, '_, A>,
        (usize, u64),
        EmissionMode,
        &mut dyn EmissionSink,
    )
        -> Result<Option<Projection>, StoredRootError<A::Error, Root::Error, C>>,
    complete: impl FnOnce(
        CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>,
    )
        -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, Root::Error, C>>,
) -> StoredRootFlow<Output, A::Error, Root::Error, C>
where
    Root: CheckedStoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    finish_open_with_read::<Root, A, C, N, Validated, Output, (), 0>(
        document,
        mode,
        layout,
        checkpoint,
        |document, positions, validated, frame| {
            let members = CanonicalStoredMembers {
                document,
                positions,
                context: StoredMemberContext::new(1, false),
            };
            validate_declared(document, &members, validated, frame)
        },
        emit_member,
        (|_, _| (), |row, _| complete(row)),
    )
}

pub(super) fn finish_open_with_read<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    C,
    const N: usize,
    Validated,
    Output,
    Read,
    const READ_BYTES: u64,
>(
    document: SourceDocument<'source, 'workspace, 'resources, A, C>,
    mode: EmissionMode,
    layout: Option<DeclaredLayout<'workspace, 'resources, A, N>>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    validate_declared: impl FnOnce(
        &SourceDocument<'source, '_, 'resources, A, C>,
        &super::StoredPositions<N>,
        &mut Option<Validated>,
        &mut MemoryReservation<'_, 'resources, A>,
    ) -> Result<
        ControlFlow<()>,
        ModelSourceError<A::Error, Root::Error, Infallible, C>,
    >,
    emit_member: impl FnMut(
        &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
        &mut Option<Validated>,
        &mut MemoryReservation<'_, '_, A>,
        (usize, u64),
        EmissionMode,
        &mut dyn EmissionSink,
    )
        -> Result<Option<Projection>, StoredRootError<A::Error, Root::Error, C>>,
    completion: (
        impl FnOnce(&[u8], Option<&Validated>) -> Read,
        impl FnOnce(
            CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>,
            Option<Read>,
        )
            -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, Root::Error, C>>,
    ),
) -> StoredRootFlow<Output, A::Error, Root::Error, C>
where
    Root: CheckedStoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if layout.is_none() && validate_complete::<Root, A, C, N>(&document)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let (read, complete) = completion;
    let compared = compare::<Root, A, C, N, Validated, Read, READ_BYTES>(
        &document,
        mode,
        layout,
        validate_declared,
        emit_member,
        read,
    )?;
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    match compared {
        StoredComparison::Verified(read) => complete(
            CanonicalStoredRoot {
                document,
                root: PhantomData,
            },
            Some(read),
        ),
        StoredComparison::Stopped => Ok(ControlFlow::Break(())),
        StoredComparison::Unavailable => {
            match validate_document_checked::<Root, A, C>(document, mode, checkpoint)? {
                ControlFlow::Continue(row) => complete(row, None),
                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            }
        }
    }
}

fn validate_complete<Root, A, C, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A, C>,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error, C>>
where
    Root: CheckedStoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Result<Projection, ModelSourceError<A::Error, Root::Error, Infallible, C>>>(),
        ],
    )
    .map_err(|source| StoredRootError::ReplaySource {
        source: source.into(),
    })?;
    let frame = document.memory.reserve(bytes);
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: document.span().start,
            source,
        },
    })?;
    Ok(
        match Root::validate_stored_model(document).map_err(validation_failure)? {
            Projection::Completed => ControlFlow::Continue(()),
            Projection::Stopped => ControlFlow::Break(()),
        },
    )
}

pub(super) fn validation_failure<A: Error + 'static, D: Error + 'static, C: Error + 'static>(
    error: ModelSourceError<A, D, Infallible, C>,
) -> StoredRootError<A, D, C> {
    match error {
        ModelSourceError::Source { source } => StoredRootError::ReplaySource { source },
        ModelSourceError::Domain { source } => StoredRootError::Model { source },
        ModelSourceError::Visitor { source } => match source {},
    }
}

enum StoredComparison<Read> {
    Unavailable,
    Stopped,
    Verified(Read),
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn compare<
    'source,
    'resources,
    Root,
    A,
    C,
    const N: usize,
    Validated,
    Read,
    const READ_BYTES: u64,
>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    mode: EmissionMode,
    observed_layout: Option<DeclaredLayout<'_, 'resources, A, N>>,
    validate_declared: impl FnOnce(
        &SourceDocument<'source, '_, 'resources, A, C>,
        &super::StoredPositions<N>,
        &mut Option<Validated>,
        &mut MemoryReservation<'_, 'resources, A>,
    ) -> Result<
        ControlFlow<()>,
        ModelSourceError<A::Error, Root::Error, Infallible, C>,
    >,
    mut emit_member: impl FnMut(
        &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
        &mut Option<Validated>,
        &mut MemoryReservation<'_, '_, A>,
        (usize, u64),
        EmissionMode,
        &mut dyn EmissionSink,
    )
        -> Result<Option<Projection>, StoredRootError<A::Error, Root::Error, C>>,
    read: impl FnOnce(&[u8], Option<&Validated>) -> Read,
) -> Result<StoredComparison<Read>, StoredRootError<A::Error, Root::Error, C>>
where
    Root: CheckedStoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if !super::in_canonical_order(&Root::MEMBERS) {
        return Ok(StoredComparison::Unavailable);
    }
    let validate_separately = observed_layout.is_some();
    let validator_bytes = size_of_val(&validate_declared);
    let replay_source =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    let comparison = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<(&mut Option<Validated>, &mut MemoryReservation<'_, '_, A>)>(),
            size_of::<Result<StoredComparison<Read>, StoredRootError<A::Error, Root::Error, C>>>(),
        ],
    )
    .map_err(replay_source)?;
    let (selection, validation) = if validate_separately {
        let validation_reply = size_of::<
            Result<ControlFlow<()>, ModelSourceError<A::Error, Root::Error, Infallible, C>>,
        >();
        let admission_reply = size_of::<Result<(), A::Error>>()
            + size_of::<Result<ControlFlow<()>, ModelProjectionError<Root::Error>>>();
        (
            0,
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    validator_bytes,
                    validation_reply.max(admission_reply),
                    size_of::<(&mut Option<Validated>, &mut MemoryReservation<'_, '_, A>)>(),
                ],
            )
            .map_err(replay_source)?,
        )
    } else {
        let result_bytes = size_of::<
            Result<
                ControlFlow<(), Option<super::StoredPositions<N>>>,
                SourceError<A::Error, Infallible, C>,
            >,
        >();
        (
            precision_wire_model::checked_workspace_size(0, &[validator_bytes, result_bytes])
                .map_err(replay_source)?,
            0,
        )
    };
    let model_or_comparison = validation.max(comparison);
    let peak = selection.max(model_or_comparison);
    let bytes = precision_wire_model::checked_workspace_size(
        peak,
        &[
            size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>>(),
            size_of::<super::StoredPositions<N>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of_val(&emit_member),
            size_of_val(&read),
            // Preparation counters move out before the name iterator is live.
            size_of::<(usize, usize, usize)>()
                .max(size_of::<std::iter::Enumerate<std::slice::Iter<'_, &str>>>()),
        ],
    )
    .map_err(replay_source)?;
    // An observed layout already pays for its positions and guard on this document's account.
    let (observed_positions, mut frame, admitted) = match observed_layout {
        Some(DeclaredLayout {
            positions,
            reservation,
        }) => (
            Some(positions),
            reservation,
            size_of::<DeclaredLayout<'_, '_, A, N>>() as u64,
        ),
        None => (None, document.memory.empty_reservation(), 0),
    };
    let admission = frame.grow(bytes - admitted);
    if projection_checkpoint().map_err(replay_source)?.is_break() {
        return Ok(StoredComparison::Stopped);
    }
    admission.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: document.span().start,
            source,
        },
    })?;
    let positions = if let Some(positions) = observed_positions {
        if projection_checkpoint().map_err(replay_source)?.is_break() {
            return Ok(StoredComparison::Stopped);
        }
        Some(positions)
    } else {
        let ControlFlow::Continue(positions) =
            declared_positions(document, document.span().start, &Root::MEMBERS)
                .map_err(|source| StoredRootError::ReplaySource { source })?
        else {
            return Ok(StoredComparison::Stopped);
        };
        positions
    };
    let Some(positions) = positions else {
        return Ok(StoredComparison::Unavailable);
    };
    let released = frame.shrink(peak - model_or_comparison);
    debug_assert!(released);
    let mut validated = None;
    if validate_separately {
        // The validator admits its result on this frame when a complete proof is ready.
        if validate_declared(document, &positions, &mut validated, &mut frame)
            .map_err(validation_failure)?
            .is_break()
        {
            return Ok(StoredComparison::Stopped);
        }
    } else {
        drop(validate_declared);
    }
    let released = frame.shrink(model_or_comparison - comparison);
    debug_assert!(released);
    let bytes = declared_member_workspace_bytes()
        .and_then(|bytes| {
            precision_wire_model::checked_workspace_size(
                bytes,
                &[
                    size_of::<CompareSink<'_>>(),
                    size_of::<MemoryReservation<'_, '_, A>>(),
                    size_of::<Result<bool, CheckedEmissionError<A::Error, C>>>(),
                ],
            )
        })
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
    let emission = document.memory.reserve(bytes.max(READ_BYTES));
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(StoredComparison::Stopped);
    }
    let _emission = emission.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: document.span().start,
            source,
        },
    })?;
    let members = CanonicalStoredMembers {
        document,
        positions: &positions,
        context: StoredMemberContext::new(1, false),
    };
    let mut sink = CompareSink::new(document.bytes);
    let projected = emit_selected_object(
        &members,
        &Root::MEMBERS,
        mode,
        &mut sink,
        |members, index, mode, sink| {
            // The comparison separately admits its name iterator. The loan
            // word is consumed before its pending result is produced.
            let retained = size_of::<(&mut dyn EmissionSink, bool)>();
            let name_workspace = declared_member_workspace_bytes()
                .map_err(replay_source)?
                .saturating_sub(retained as u64);
            emit_member(
                members,
                &mut validated,
                &mut frame,
                (index, name_workspace),
                mode,
                sink,
            )
        },
    )?;
    match projected {
        Some(Projection::Completed) => {
            sink.finish().map_err(emission_failure)?;
            // The comparator's scratch is idle. Reuse it to read from the accepted bytes.
            Ok(StoredComparison::Verified(read(
                document.bytes,
                validated.as_ref(),
            )))
        }
        Some(Projection::Stopped) => Ok(StoredComparison::Stopped),
        None => Ok(StoredComparison::Unavailable),
    }
}

fn emit_object<Root, A, C, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
) -> Result<Option<Projection>, StoredRootError<A::Error, Root::Error, C>>
where
    Root: CheckedStoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    emit_selected_object(
        members,
        &Root::MEMBERS,
        mode,
        sink,
        Root::emit_member::<A, C>,
    )
}

pub(super) fn emit_selected_object<A, Domain, C, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    names: &[&str; N],
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    mut emit_member: impl FnMut(
        &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
        usize,
        EmissionMode,
        &mut dyn EmissionSink,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>>,
) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
{
    let stopped = || {
        if projection_checkpoint()
            .map_err(CheckedEmissionError::Projection)?
            .is_break()
        {
            return Ok(true);
        }
        let checked = members
            .document
            .checkpoint
            .map_or(Ok(()), |checkpoint| checkpoint());
        if projection_checkpoint()
            .map_err(CheckedEmissionError::Projection)?
            .is_break()
        {
            return Ok(true);
        }
        checked
            .map_err(CheckedEmissionError::Checkpoint)
            .map(|()| false)
    };
    if stopped().map_err(|source| StoredRootError::CheckedEmission { source })? {
        return Ok(Some(Projection::Stopped));
    }
    sink.accept(b"{").map_err(emission_failure)?;
    let mut first = true;
    for (index, name) in names.iter().enumerate() {
        if members.positions.get(index).is_none() {
            continue;
        }
        if stopped().map_err(|source| StoredRootError::CheckedEmission { source })? {
            return Ok(Some(Projection::Stopped));
        }
        emit_declared_member_name(name, mode, first, sink).map_err(emission_failure)?;
        first = false;
        match emit_member(members, index, mode, sink)? {
            Some(Projection::Completed) => {}
            outcome => return Ok(outcome),
        }
    }
    if stopped().map_err(|source| StoredRootError::CheckedEmission { source })? {
        return Ok(Some(Projection::Stopped));
    }
    sink.accept(b"}").map_err(emission_failure)?;
    Ok(Some(Projection::Completed))
}

pub(super) fn member_payload_handoff_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<(&mut MemoryReservation<'_, '_, A>, u64, usize)>()
        + size_of::<Result<(), A::Error>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>()
}

/// Runs a member payload after its name emitter has finished using workspace.
/// A terminal payload result leaves the name workspace released.
pub(super) fn emit_member_payload<'workspace, 'resources, A, Domain, C, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    index: usize,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
    name_workspace: u64,
    emit: impl FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>>,
) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
{
    let replay_failure =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    if !std::ptr::eq(frame.workspace(), members.memory()) || !frame.shrink(name_workspace) {
        return Err(replay_failure(
            precision_wire_model::ProjectionError::UnreportedTypedFailure,
        ));
    }
    let completed = emit(frame)?;
    if completed != Some(Projection::Completed) {
        return Ok(completed);
    }
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let admission = frame.grow(name_workspace);
    match projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Some(Projection::Stopped)),
        Err(source) => {
            drop(admission);
            return Err(replay_failure(source));
        }
    }
    admission.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: members
                .positions
                .get(index)
                .map_or(members.document.span().start, SourcePosition::value),
            source,
        },
    })?;
    Ok(Some(Projection::Completed))
}

pub(super) fn emission_failure<A: Error + 'static, D: Error + 'static, C: Error + 'static>(
    source: EmissionError,
) -> StoredRootError<A, D, C> {
    match source {
        EmissionError::Mismatch => StoredRootError::NotCanonical,
        source => StoredRootError::Emission { source },
    }
}
