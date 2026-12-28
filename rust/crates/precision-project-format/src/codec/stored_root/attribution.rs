use crate::codec::stored_root::StoredMemberContext;

use std::{convert::Infallible, error::Error, num::NonZeroU16, ops::ControlFlow};

use precision_attribution::{
    AuthorKind, ClientKind, DecisionOrigin, ModelKind, TrackedAttribution, TrackingLevel,
};
use precision_bounded_text::TextKind;
use precision_claims::StoredAttributionIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    ModelOperation, ModelVisitor, Projection, ProjectionError, SourceModel, SourceNode,
    SourcePosition, WireNode, WireText, WireValue, checked_workspace_size, projection_checkpoint,
};

use super::StoredRootFlow;
use super::canonical_literal::CanonicalLiteral;
use super::checked_members::{
    emit_member_payload, emit_selected_object, member_payload_handoff_bytes,
};
use super::declared_root::ObservedMembers;
use super::element::{check_member_authority, member_authority_bytes};
use super::native_fact::emit_checked_bytes;
use super::positions::{CompactStoredPositions, FieldwisePositions};
use super::value::{position_scan_reply_bytes, scan_ordered_positions};
use super::{
    CanonicalStoredMembers, EmissionMode, SourceDocument, StoredPositions, StoredRootError,
};
use crate::codec::emission::declared_member_workspace_bytes;
use crate::codec::source::{
    ClaimTextPaths, accepts_checked_text_spelling, checked_text_spelling_workspace_bytes,
};
use crate::codec::{
    CheckedSourceEvent, EmissionError, EmissionSink, ModelSourceError, SourceError,
};

const ATTRIBUTION_NAMES: [&str; 5] = ["author", "client", "decision_origin", "level", "llm"];
const PARTICIPATION_NAMES: [&str; 2] = ["decision_origin", "model"];
const AUTHOR: usize = 0;
const CLIENT: usize = 1;
const REDUCED_ORIGIN: usize = 2;
const LEVEL: usize = 3;
const PARTICIPATION: usize = 4;
const LLM_ORIGIN: usize = 0;
const MODEL: usize = 1;
const ATTRIBUTION_SHAPE_BYTES: usize = size_of::<(bool, bool, bool, Option<SourcePosition>)>();

type AttributionError = <TrackedAttribution as SourceModel>::Error;
type Compared<A, C> = Result<Option<Projection>, StoredRootError<A, AttributionError, C>>;
type Selected<A, C, AttributionPositions, ParticipationPositions> = Result<
    ControlFlow<(), Option<AttributionLayout<AttributionPositions, ParticipationPositions>>>,
    SourceError<A, Infallible, C>,
>;

enum NamedAttribution {
    Minimal,
    Reduced(DecisionOrigin),
    Complete(Option<SourcePosition>),
}

/// Valid only for the original document and the observed Attribution value.
#[derive(Clone, Copy)]
pub(super) struct ValidatedAttribution<'source> {
    source: &'source [u8],
    position: SourcePosition,
    identity: StoredAttributionIdentity,
    texts: StoredPositions<3>,
    spelling_widths: [Option<NonZeroU16>; 3],
    plain_spelling: [bool; 3],
}

impl<'document> ValidatedAttribution<'document> {
    pub(super) const fn original_source(&self) -> &'document [u8] {
        self.source
    }

    pub(super) fn covers(&self, source: &[u8], position: SourcePosition) -> bool {
        std::ptr::eq(self.source, source) && self.position == position
    }

    pub(super) const fn identity(&self) -> StoredAttributionIdentity {
        self.identity
    }

    pub(super) fn identity_texts(&self) -> [Option<SourcePosition>; 3] {
        std::array::from_fn(|slot| self.texts.get(slot))
    }

    pub(super) fn client_position(&self) -> Option<SourcePosition> {
        self.texts.get(0)
    }

    pub(super) fn author_position(&self) -> Option<SourcePosition> {
        self.texts.get(1)
    }

    pub(super) fn model_position(&self) -> Option<SourcePosition> {
        self.texts.get(2)
    }

    /// Original position and proved plain width of a validated identity leaf.
    pub(super) fn identity_text_extent(
        &self,
        slot: usize,
    ) -> Option<(SourcePosition, Option<NonZeroU16>)> {
        let position = self.texts.get(slot)?;
        let width = if *self.plain_spelling.get(slot)? {
            *self.spelling_widths.get(slot)?
        } else {
            None
        };
        Some((position, width))
    }

    pub(super) fn take_canonical(
        &self,
        source: &[u8],
        cursor: &mut CanonicalLiteral<'_>,
    ) -> Option<()> {
        if !self.covers(source, self.position) || !cursor.at(self.position) {
            return None;
        }
        cursor.take(b"{")?;
        if matches!(self.identity, StoredAttributionIdentity::Complete(_)) {
            cursor.take(b"\"author\":")?;
            cursor.text(self.author_position()?, AuthorKind::MAX_BYTES)?;
            cursor.take(b",")?;
        }
        cursor.take(b"\"client\":")?;
        cursor.text(self.client_position()?, ClientKind::MAX_BYTES)?;
        if let StoredAttributionIdentity::Reduced(origin) = self.identity {
            cursor.take(b",\"decision_origin\":")?;
            cursor.literal_text(origin.name())?;
        }
        cursor.take(b",\"level\":")?;
        cursor.literal_text(self.identity.level().name())?;
        if let StoredAttributionIdentity::Complete(Some(origin)) = self.identity {
            cursor.take(b",\"llm\":{\"decision_origin\":")?;
            cursor.literal_text(origin.name())?;
            if let Some(model) = self.model_position() {
                cursor.take(b",\"model\":")?;
                cursor.text(model, ModelKind::MAX_BYTES)?;
            }
            cursor.take(b"}")?;
        }
        cursor.take(b"}")
    }

    fn proved_text<'source>(
        &self,
        source: &'source [u8],
        slot: usize,
        position: SourcePosition,
    ) -> Option<&'source [u8]> {
        if !std::ptr::eq(self.source, source) || self.texts.get(slot) != Some(position) {
            return None;
        }
        let start = position.value();
        let width = usize::from(self.spelling_widths.get(slot).copied().flatten()?.get());
        let end = start.checked_add(width)?;
        source.get(start..end)
    }
}

/// Collects positive attribution evidence during the checked Claim scan.
pub(super) struct AttributionObservation<'source> {
    source: &'source [u8],
    attribution: ObservedMembers<5>,
    participation: ObservedMembers<2>,
    in_participation: bool,
    spelling_widths: [Option<NonZeroU16>; 3],
    plain_spelling: [bool; 3],
}

impl<'source> AttributionObservation<'source> {
    pub(super) fn new(source: &'source [u8]) -> Self {
        Self {
            source,
            attribution: ObservedMembers::default(),
            participation: ObservedMembers::default(),
            in_participation: false,
            spelling_widths: [None; 3],
            plain_spelling: [false; 3],
        }
    }

    pub(super) const fn source(&self) -> &'source [u8] {
        self.source
    }

    pub(super) const fn workspace_bytes() -> usize {
        checked_text_spelling_workspace_bytes()
            + size_of::<(&Self, &[u8], &CheckedSourceEvent<'_>)>()
            + size_of::<Option<usize>>()
            + size_of::<Option<&[u8]>>()
            + size_of::<SourcePosition>()
            + size_of::<Option<NonZeroU16>>()
    }

    pub(super) const fn proof_workspace_bytes<A: ResourceAdmission + ?Sized, C: Error + 'static>()
    -> usize {
        size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 5, C>>()
            + size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 2, C>>()
            + size_of::<Option<&StoredPositions<5>>>()
            + size_of::<Option<&StoredPositions<2>>>()
            + ATTRIBUTION_SHAPE_BYTES
            + size_of::<Option<NamedAttribution>>()
            + size_of::<StoredAttributionIdentity>()
            + size_of::<StoredPositions<3>>()
            + size_of::<[Option<NonZeroU16>; 3]>()
            + size_of::<[bool; 3]>()
            + size_of::<(&Self, &SourceDocument<'_, '_, '_, A, C>, SourcePosition)>()
    }

    pub(super) fn observe(&mut self, event: &CheckedSourceEvent<'source>) {
        if event.depth == 2 && matches!(event.token, justjson::CheckedToken::Object) {
            self.attribution
                .set_start(SourcePosition::new(event.span.start));
        }
        if event.depth == 3 {
            if event.member_name {
                self.in_participation = false;
            }
            let accepted = match self
                .attribution
                .observe(self.source, event, &ATTRIBUTION_NAMES)
            {
                Some(AUTHOR) => self.observe_identity_leaf::<AuthorKind>(1, event),
                Some(CLIENT) => self.observe_identity_leaf::<ClientKind>(0, event),
                Some(PARTICIPATION) if matches!(event.token, justjson::CheckedToken::Object) => {
                    self.in_participation = true;
                    self.participation
                        .set_start(SourcePosition::new(event.span.start));
                    true
                }
                _ => true,
            };
            self.attribution.rejected |= !accepted;
        }
        if self.in_participation
            && event.depth == 4
            && self
                .participation
                .observe(self.source, event, &PARTICIPATION_NAMES)
                == Some(MODEL)
        {
            let accepted = self.observe_identity_leaf::<ModelKind>(2, event);
            self.participation.rejected |= !accepted;
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "the callers name one of the declared identity texts"
    )]
    fn observe_identity_leaf<K: TextKind>(
        &mut self,
        slot: usize,
        event: &CheckedSourceEvent<'source>,
    ) -> bool {
        let accepted = observe_leaf::<K>(self.source, event, &mut self.spelling_widths[slot]);
        self.plain_spelling[slot] = accepted
            && self.spelling_widths[slot].is_some_and(|width| {
                matches!(
                    &event.token,
                    justjson::CheckedToken::String(text)
                        if usize::from(width.get()).checked_sub(2) == Some(text.decoded_len())
                )
            });
        accepted
    }

    pub(super) fn prove<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        document: &SourceDocument<'_, '_, '_, A, C>,
        position: SourcePosition,
    ) -> Option<ValidatedAttribution<'source>> {
        if !std::ptr::eq(self.source, document.bytes) {
            return None;
        }
        let positions = self.attribution.positions_at(position)?;
        let attribution = CanonicalStoredMembers {
            document,
            positions,
            context: StoredMemberContext::new(3, false),
        };
        let mut texts = StoredPositions::from_slots(|slot| match slot {
            0 => positions.get(CLIENT),
            1 => positions.get(AUTHOR),
            _ => None,
        });
        let identity = match named_attribution(&attribution)? {
            NamedAttribution::Minimal => StoredAttributionIdentity::Minimal,
            NamedAttribution::Reduced(origin) => StoredAttributionIdentity::Reduced(origin),
            NamedAttribution::Complete(None) => StoredAttributionIdentity::Complete(None),
            NamedAttribution::Complete(Some(start)) => {
                let positions = self.participation.positions_at(start)?;
                let participation = CanonicalStoredMembers {
                    document,
                    positions,
                    context: StoredMemberContext::new(4, false),
                };
                texts.set(2, positions.get(MODEL));
                StoredAttributionIdentity::Complete(Some(participation_origin(&participation)?))
            }
        };
        Some(ValidatedAttribution {
            source: self.source,
            position,
            identity,
            texts,
            spelling_widths: self.spelling_widths,
            plain_spelling: self.plain_spelling,
        })
    }
}

pub(super) fn observe_leaf<K: TextKind>(
    source: &[u8],
    event: &CheckedSourceEvent<'_>,
    spelling: &mut Option<NonZeroU16>,
) -> bool {
    match &event.token {
        justjson::CheckedToken::String(text) => {
            let Some(token) = source.get(event.span.clone()) else {
                return false;
            };
            let (accepted, width) = accepts_checked_text_spelling::<K>(text, token);
            *spelling = width;
            accepted
        }
        _ => false,
    }
}

struct AttributionLayout<AttributionPositions, ParticipationPositions> {
    attribution: AttributionPositions,
    participation: Option<ParticipationPositions>,
}

impl<A: ResourceAdmission + ?Sized, const N: usize, C: Error + 'static>
    CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>
{
    /// Reuses the immutable, fully validated text leaves of a named attribution.
    pub(super) fn emit_checked_attribution(
        &self,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        proof: Option<&ValidatedAttribution<'_>>,
    ) -> Compared<A::Error, C> {
        if CompactStoredPositions::<5>::supports_extent(self.document.bytes.len()) {
            self.emit_attribution_with_positions::<CompactStoredPositions<5>, CompactStoredPositions<2>>(index, mode, sink, proof)
        } else {
            self.emit_attribution_with_positions::<StoredPositions<5>, StoredPositions<2>>(
                index, mode, sink, proof,
            )
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn emit_attribution_with_positions<
        AttributionPositions: FieldwisePositions<5>,
        ParticipationPositions: FieldwisePositions<2>,
    >(
        &self,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        proof: Option<&ValidatedAttribution<'_>>,
    ) -> Compared<A::Error, C> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        let proof = proof.filter(|proof| proof.covers(self.document.bytes, position));
        let proof_bytes = proof.map_or(0, |_| size_of::<&ValidatedAttribution<'_>>());
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let frame_bytes = checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<(&Self, usize, EmissionMode, &mut dyn EmissionSink)>(),
                proof_bytes,
            ],
        )
        .map_err(replay_failure)?;
        let select = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 5, C>>()
            .max(size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 2, C>>())
            + ATTRIBUTION_SHAPE_BYTES
            + size_of::<Option<NamedAttribution>>();
        let scan = position_scan_reply_bytes::<A, C>().max(size_of::<
            Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>,
        >());
        let preparation = select
            .max(scan)
            .max(size_of::<
                Selected<A::Error, C, AttributionPositions, ParticipationPositions>,
            >())
            .max(
                size_of::<Result<(), A::Error>>()
                    + size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            );
        let selecting_bytes = checked_workspace_size(
            frame_bytes,
            &[
                size_of::<AttributionLayout<AttributionPositions, ParticipationPositions>>(),
                size_of::<(&SourceDocument<'_, '_, '_, A, C>, usize, usize)>(),
                preparation,
            ],
        )
        .map_err(replay_failure)?;
        let name_workspace = declared_member_workspace_bytes().map_err(replay_failure)?;
        let emission_base = frame_bytes
            .checked_add(name_workspace)
            .ok_or(ProjectionError::WorkspaceSizeOverflow)
            .map_err(replay_failure)?;
        // The nested object starts after the enclosing member name finishes.
        // Both use the same name-emission workspace.
        #[expect(
            clippy::mut_mut,
            reason = "the charge sizes the reborrow the frame holds"
        )]
        let emission_bytes = checked_workspace_size(
            emission_base,
            &[
                size_of::<AttributionLayout<AttributionPositions, ParticipationPositions>>(),
                size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 5, C>>(),
                size_of::<Option<CanonicalStoredMembers<'_, '_, '_, '_, A, 2, C>>>(),
                size_of::<Compared<A::Error, C>>(),
                validated_text_reply_bytes::<A, AttributionError, C>(),
                size_of::<&Option<CanonicalStoredMembers<'_, '_, '_, '_, A, 2, C>>>(),
                size_of::<(
                    &mut MemoryReservation<'_, '_, A>,
                    &mut &mut MemoryReservation<'_, '_, A>,
                )>(),
                member_payload_handoff_bytes::<A>(),
                size_of::<(&u64, &u64)>(),
            ],
        )
        .map_err(replay_failure)?;
        let frame = self.memory().reserve(selecting_bytes);
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission { offset, source },
        })?;
        let ControlFlow::Continue(layout) = select_attribution::<
            _,
            _,
            AttributionPositions,
            ParticipationPositions,
        >(self.document, offset, self.context.depth())
        .map_err(|source| StoredRootError::ReplaySource { source })?
        else {
            return Ok(Some(Projection::Stopped));
        };
        let Some(AttributionLayout {
            attribution,
            participation,
        }) = layout
        else {
            drop(frame);
            return self
                .emit_checked_field::<TrackedAttribution, _>(index, mode, sink, |source| source);
        };
        // Selection finishes before either member emitter is active.
        if emission_bytes > selecting_bytes {
            let admitted = frame.grow(emission_bytes - selecting_bytes);
            if projection_checkpoint().map_err(replay_failure)?.is_break() {
                return Ok(Some(Projection::Stopped));
            }
            admitted.map_err(|source| StoredRootError::ReplaySource {
                source: SourceError::Admission { offset, source },
            })?;
        } else {
            let released = frame.shrink(selecting_bytes - emission_bytes);
            debug_assert!(released);
        }
        let attribution = CanonicalStoredMembers {
            document: self.document,
            positions: &attribution,
            context: StoredMemberContext::new(self.context.depth() + 1, false),
        };
        let participation = participation
            .as_ref()
            .map(|positions| CanonicalStoredMembers {
                document: self.document,
                positions,
                context: StoredMemberContext::new(self.context.depth() + 2, false),
            });
        emit_selected_object(
            &attribution,
            &ATTRIBUTION_NAMES,
            mode,
            sink,
            |members, index, mode, sink| {
                if index == PARTICIPATION {
                    let participation =
                        participation.as_ref().ok_or(StoredRootError::Emission {
                            source: EmissionError::ReplayChanged,
                        })?;
                    emit_selected_object(
                        participation,
                        &PARTICIPATION_NAMES,
                        mode,
                        sink,
                        |members, index, mode, sink| {
                            emit_member_payload(
                                members,
                                index,
                                &mut frame,
                                name_workspace,
                                |frame| {
                                    emit_validated_text(
                                        members,
                                        index,
                                        mode,
                                        sink,
                                        frame,
                                        |source, position| {
                                            proof
                                                .filter(|_| index == MODEL)?
                                                .proved_text(source, 2, position)
                                        },
                                    )
                                },
                            )
                        },
                    )
                } else {
                    emit_member_payload(members, index, &mut frame, name_workspace, |frame| {
                        let slot = match index {
                            CLIENT => Some(0),
                            AUTHOR => Some(1),
                            _ => None,
                        };
                        emit_validated_text(
                            members,
                            index,
                            mode,
                            sink,
                            frame,
                            |source, position| proof?.proved_text(source, slot?, position),
                        )
                    })
                }
            },
        )
    }
}

fn select_attribution<A, C, AttributionPositions, ParticipationPositions>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    depth: usize,
) -> Selected<A::Error, C, AttributionPositions, ParticipationPositions>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    AttributionPositions: FieldwisePositions<5>,
    ParticipationPositions: FieldwisePositions<2>,
{
    let mut attribution = AttributionPositions::empty();
    let ControlFlow::Continue(supported) =
        select_text_positions(document, offset, &ATTRIBUTION_NAMES, &mut attribution)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if !supported {
        return Ok(ControlFlow::Continue(None));
    }
    let declaration = {
        let members = CanonicalStoredMembers {
            document,
            positions: &attribution,
            context: StoredMemberContext::new(depth + 1, false),
        };
        named_attribution(&members)
    };
    let Some(declaration) = declaration else {
        return Ok(ControlFlow::Continue(None));
    };
    let participation = match declaration {
        NamedAttribution::Complete(Some(position)) => {
            let mut positions = ParticipationPositions::empty();
            let ControlFlow::Continue(supported) = select_text_positions(
                document,
                position.value(),
                &PARTICIPATION_NAMES,
                &mut positions,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if !supported {
                return Ok(ControlFlow::Continue(None));
            }
            let members = CanonicalStoredMembers {
                document,
                positions: &positions,
                context: StoredMemberContext::new(depth + 2, false),
            };
            if participation_origin(&members).is_none() {
                return Ok(ControlFlow::Continue(None));
            }
            Some(positions)
        }
        _ => None,
    };
    Ok(ControlFlow::Continue(Some(AttributionLayout {
        attribution,
        participation,
    })))
}

fn named_attribution<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    attribution: &CanonicalStoredMembers<'_, '_, '_, '_, A, 5, C>,
) -> Option<NamedAttribution> {
    if !attribution.is_text(CLIENT) {
        return None;
    }
    // Each tracked form keeps exactly these fields. Other source shapes use the ordinary model.
    let present = (
        attribution.positions.get(AUTHOR).is_some(),
        attribution.positions.get(REDUCED_ORIGIN).is_some(),
        attribution.positions.get(LEVEL).is_some(),
        attribution.positions.get(PARTICIPATION),
    );
    match present {
        (true, false, true, participation)
            if attribution.has_text(LEVEL, TrackingLevel::Complete.name())
                && attribution.is_text(AUTHOR) =>
        {
            Some(NamedAttribution::Complete(participation))
        }
        (false, true, true, None) if attribution.has_text(LEVEL, TrackingLevel::Reduced.name()) => {
            literal_origin(attribution, REDUCED_ORIGIN).map(NamedAttribution::Reduced)
        }
        (false, false, true, None)
            if attribution.has_text(LEVEL, TrackingLevel::Minimal.name()) =>
        {
            Some(NamedAttribution::Minimal)
        }
        _ => None,
    }
}

fn participation_origin<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 2, C>,
) -> Option<DecisionOrigin> {
    if members.positions.get(MODEL).is_some() && !members.is_text(MODEL) {
        return None;
    }
    literal_origin(members, LLM_ORIGIN)
}

fn select_text_positions<A, C, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    names: &[&str; N],
    positions: &mut Positions,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: FieldwisePositions<N>,
{
    if document.bytes.get(offset) != Some(&b'{') {
        return Ok(ControlFlow::Continue(false));
    }
    scan_ordered_positions(document, offset, names, positions)
}

fn literal_origin<A: ResourceAdmission + ?Sized, const N: usize, C: Error + 'static>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    index: usize,
) -> Option<DecisionOrigin> {
    [DecisionOrigin::Human, DecisionOrigin::Llm]
        .into_iter()
        .find(|origin| members.has_text(index, origin.name()))
}

pub(super) fn validated_text_reply_bytes<
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
>() -> usize {
    let preflight = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
        + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    size_of::<Result<Option<Projection>, StoredRootError<A::Error, Domain, C>>>().max(preflight)
}

pub(super) fn emit_validated_text<
    'source,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    const N: usize,
    C: Error + 'static,
>(
    members: &CanonicalStoredMembers<'_, 'source, '_, '_, A, N, C>,
    index: usize,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    reply: &mut MemoryReservation<'_, '_, A>,
    proved: impl FnOnce(&'source [u8], SourcePosition) -> Option<&'source [u8]>,
) -> Result<Option<Projection>, StoredRootError<A::Error, Domain, C>> {
    // The enclosing member consumer keeps its uninitialized reply admitted.
    let available = validated_text_reply_bytes::<A, Domain, C>();
    let available = if std::ptr::eq(reply.workspace(), members.memory())
        && reply.retained_bytes() >= available as u64
    {
        available
    } else {
        0
    };
    if available != 0
        && let Some(position) = members.positions.get(index)
    {
        match checked_text_spelling(members.document, position, reply, available, proved)? {
            ControlFlow::Break(()) => return Ok(Some(Projection::Stopped)),
            ControlFlow::Continue(Some(spelling)) => {
                return emit_checked_bytes(spelling, members.document, position, sink).map(Some);
            }
            ControlFlow::Continue(None) => {}
        }
    }
    members.emit_replayed_field::<ValidatedText<'_>, _>(index, mode, sink, available, |source| {
        StoredRootError::ReplaySource {
            source: source.into(),
        }
    })
}

/// Borrows the canonical spelling of an already validated member.
/// Source authority still controls both byte delivery and any original stop.
fn checked_text_spelling<
    'source,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
>(
    document: &SourceDocument<'source, '_, '_, A, C>,
    position: SourcePosition,
    frame: &mut MemoryReservation<'_, '_, A>,
    available_reply: usize,
    proved: impl FnOnce(&'source [u8], SourcePosition) -> Option<&'source [u8]>,
) -> StoredRootFlow<Option<&'source [u8]>, A::Error, Domain, C> {
    let fail = |source: ProjectionError| StoredRootError::ReplaySource {
        source: source.into(),
    };
    let scan = ClaimTextPaths::plain_text_at_bytes() + size_of::<Option<usize>>();
    let authority = member_authority_bytes::<ValidatedText<'_>, A, C>() + size_of::<&[u8]>();
    let grow =
        size_of::<Result<(), A::Error>>() + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let selection =
        size_of::<Result<ControlFlow<(), Option<&[u8]>>, StoredRootError<A::Error, Domain, C>>>();
    let phase = scan.max(authority).max(grow).max(selection);
    let bytes = checked_workspace_size(
        phase as u64,
        &[
            size_of::<(
                &SourceDocument<'_, '_, '_, A, C>,
                &mut MemoryReservation<'_, '_, A>,
                SourcePosition,
                u64,
            )>(),
            size_of_val(&proved),
        ],
    )
    .map_err(fail)?;
    let extra = bytes.saturating_sub(available_reply as u64);
    let admitted = if extra == 0 {
        Ok(())
    } else {
        frame.grow(extra)
    };
    let reserved = admitted.is_ok();
    let checked = (|| {
        if projection_checkpoint().map_err(fail)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let offset = position.value();
        admitted.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission { offset, source },
        })?;
        let spelling = proved(document.bytes, position).or_else(|| {
            let width =
                ClaimTextPaths::plain_text_at(document.bytes, position, document.bytes.len())?
                    .len()
                    + 2;
            document.bytes.get(offset..offset + width)
        });
        let Some(spelling) = spelling else {
            return Ok(ControlFlow::Continue(None));
        };
        let checked = check_member_authority::<ValidatedText<'_>, A, C>(document, offset)
            .map_err(text_authority_failure)?;
        Ok(checked.map_continue(|()| Some(spelling)))
    })();
    if reserved {
        let released = frame.shrink(extra);
        debug_assert!(released);
    }
    checked
}

fn text_authority_failure<A: Error + 'static, Domain: Error + 'static, C: Error + 'static>(
    error: ModelSourceError<A, ProjectionError, Infallible, C>,
) -> StoredRootError<A, Domain, C> {
    match error {
        ModelSourceError::Source { source } => StoredRootError::ReplaySource { source },
        ModelSourceError::Domain { source } => StoredRootError::ReplaySource {
            source: source.into(),
        },
        ModelSourceError::Visitor { source } => match source {},
    }
}

fn replay_failure<A: Error + 'static, C: Error + 'static>(
    source: ProjectionError,
) -> StoredRootError<A, AttributionError, C> {
    StoredRootError::ReplaySource {
        source: source.into(),
    }
}

/// The selected field has already passed its domain model in the same document.
#[derive(Debug)]
struct ValidatedText<'source>(WireText<'source>);

impl WireValue for ValidatedText<'_> {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Text(self.0))
    }
}

impl SourceModel for ValidatedText<'_> {
    type Error = ProjectionError;

    fn classify_source_failure(_: &Self::Error) -> precision_wire_model::SourceFailureClass {
        precision_wire_model::SourceFailureClass::Operational
    }

    fn visit_source_failure_diagnostics(
        _: &mut Self::Error,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Text(text) = source else {
            return Err(ProjectionError::UnreportedTypedFailure);
        };
        let bytes = const {
            checked_workspace_size(
                0,
                &[
                    size_of::<ValidatedText<'_>>(),
                    size_of::<(WireText<'_>, &mut ModelVisitor<'_>)>(),
                    size_of::<ControlFlow<()>>(),
                    size_of::<Result<Projection, ProjectionError>>(),
                    size_of::<Result<ControlFlow<(), Projection>, ProjectionError>>(),
                ],
            )
        }?;
        let value = operation.context().with_local_scratch(
            bytes,
            || Ok(visitor(&ValidatedText(text)).into()),
            |source| source,
        )?;
        Ok(match value {
            ControlFlow::Break(()) => Projection::Stopped,
            ControlFlow::Continue(projection) => projection,
        })
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};

    use super::*;
    use crate::codec::CompareSink;

    #[test]
    fn lexical_attribution_proof_requires_the_exact_shape_and_valid_decoded_text() {
        use std::cell::Cell;

        for (stored, expected) in [
            (r#"{"client":"cli","level":"minimal"}"#, true),
            (
                r#"{"client":"cli","decision_origin":"human","level":"reduced"}"#,
                true,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"llm","model":"m\u00e9\uD801\uDC00\"\\x"}}"#,
                true,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"llm","model":"m\u0020"}}"#,
                false,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"llm","model":null}}"#,
                false,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"model":"m"}}"#,
                false,
            ),
            (
                r#"{"client":"cli","client":"different","level":"minimal"}"#,
                false,
            ),
        ] {
            let prefix = r#"{"content":{"attribution":"#;
            let bytes = format!("{prefix}{stored}}}}}");
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let calls = Cell::new(0);
            let checkpoint = || {
                calls.set(calls.get() + 1);
                Ok::<(), Infallible>(())
            };
            assert!(
                SourceDocument::parse_checked_started(
                    bytes.as_bytes(),
                    &memory,
                    &checkpoint,
                    &mut |_, _| ControlFlow::Continue(()),
                )
                .unwrap()
                .is_continue()
            );
            let mandatory_calls = calls.replace(0);
            let mut observation = AttributionObservation::new(bytes.as_bytes());
            let ControlFlow::Continue((document, _document_memory)) =
                SourceDocument::parse_checked_started(
                    bytes.as_bytes(),
                    &memory,
                    &checkpoint,
                    &mut |event, _| {
                        observation.observe(&event);
                        ControlFlow::Continue(())
                    },
                )
                .unwrap()
            else {
                panic!("stopped parsing")
            };
            assert_eq!(calls.get(), mandatory_calls);
            let position = SourcePosition::new(prefix.len());
            let proof = observation.prove(&document, position);
            assert_eq!(
                proof.is_some_and(|proof| proof.covers(bytes.as_bytes(), position)),
                expected,
                "{stored}"
            );
            assert!(
                observation
                    .prove(&document, SourcePosition::new(0))
                    .is_none()
            );
            if let Some(proof) = proof {
                let client = bytes.find(r#""cli""#).unwrap();
                let mut different = bytes.clone().into_bytes();
                different[client + 1] = b' ';
                let ControlFlow::Continue(other) =
                    SourceDocument::parse_checked(&different, &memory, &checkpoint).unwrap()
                else {
                    panic!("stopped parsing a different document")
                };
                assert!(observation.prove(&other, position).is_none());
                assert!(!proof.covers(&different, position));
            }
        }
    }

    #[test]
    fn attribution_comparison_keeps_canonical_spelling_and_omissions() {
        let cases = [
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"llm","model":"m\u00e9\"\\x"}}"#,
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"llm","model":"mé\"\\x"}}"#,
                true,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"human"}}"#,
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"human"}}"#,
                true,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"human","model":null}}"#,
                r#"{"author":"audit","client":"cli","level":"complete","llm":{"decision_origin":"human"}}"#,
                false,
            ),
            (
                r#"{"author":"audit","client":"cli","level":"complete","llm":null}"#,
                r#"{"author":"audit","client":"cli","level":"complete"}"#,
                false,
            ),
            (
                r#"{"client":"cli","decision_origin":"human","level":"reduced"}"#,
                r#"{"client":"cli","decision_origin":"human","level":"reduced"}"#,
                true,
            ),
            (
                r#"{"client":"cli","level":"minimal"}"#,
                r#"{"client":"cli","level":"minimal"}"#,
                true,
            ),
            (
                r#"{"client":"cli","level":"minim\u0061l"}"#,
                r#"{"client":"cli","level":"minimal"}"#,
                false,
            ),
        ];
        for (stored, expected, detached) in cases {
            let bytes = format!(r#"{{"attribution":{stored}}}"#);
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(32).unwrap();
            let checkpoint = || Ok::<(), Infallible>(());
            let ControlFlow::Continue(document) =
                SourceDocument::parse_checked(bytes.as_bytes(), &memory, &checkpoint).unwrap()
            else {
                panic!("stopped parsing")
            };
            let mut positions = StoredPositions::<1>::empty();
            let ControlFlow::Continue(true) =
                select_text_positions(&document, 0, &["attribution"], &mut positions).unwrap()
            else {
                panic!("missing attribution")
            };
            let members = CanonicalStoredMembers {
                document: &document,
                positions: &positions,
                context: StoredMemberContext::new(1, false),
            };
            assert_eq!(
                members
                    .replay::<TrackedAttribution, Infallible>(0, &mut |_, _| Ok(
                        ControlFlow::Continue(())
                    ),)
                    .unwrap(),
                Some(Projection::Completed),
                "{stored}"
            );
            let offset = members.positions.get(0).unwrap().value();
            let ControlFlow::Continue(selected) =
                select_attribution::<_, _, StoredPositions<5>, StoredPositions<2>>(
                    &document,
                    offset,
                    members.context.depth(),
                )
                .unwrap()
            else {
                panic!("stopped selecting")
            };
            assert_eq!(selected.is_some(), detached, "{stored}");
            for mode in [EmissionMode::Record, EmissionMode::Identity] {
                let mut sink = CompareSink::new(expected.as_bytes());
                assert_eq!(
                    members
                        .emit_checked_attribution(0, mode, &mut sink, None)
                        .unwrap(),
                    Some(Projection::Completed),
                    "{stored}"
                );
                sink.finish().unwrap();
            }
            assert_eq!(memory.retained_bytes(), 32, "{stored}");
            drop(sibling);
        }
    }
}
