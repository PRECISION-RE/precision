use crate::codec::stored_root::StoredMemberContext;

use std::{cell::Cell, convert::Infallible, error::Error, num::NonZeroU16, ops::ControlFlow};

use precision_attribution::TrackedAttribution;
use precision_bounded_text::TextKind;
use precision_claims::{
    ClaimContent, ClaimDecision, Element, EvidenceClass, EvidenceDetail, EvidenceDetailKind,
    FactKey, FactKind, FactValue, ImageAnchor, NameRole, Producer, ProducerNameKind,
    ProducerVersionKind, SourceClass, StoredClaimDeclaration, StoredClaimIdentityInputs,
    SymbolNameKind,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    ModelProjectionError, Projection, SourceConstruction, SourceContext, SourceModel,
    SourcePosition, checked_workspace_size, model_projection_checkpoint, projection_checkpoint,
};

use super::attribution::{
    AttributionObservation, ValidatedAttribution, emit_validated_text, observe_leaf,
    validated_text_reply_bytes,
};
use super::canonical_literal::CanonicalLiteral;
use super::checked_members::{
    emit_member_payload, emit_selected_object, member_payload_handoff_bytes, validation_failure,
};
use super::claim::{CLAIM_SUFFIX_PROOF_BYTES, claim_suffix_is_canonical};
use super::declared_root::ObservedMembers;
use super::element::{
    AddressSpelling, CheckedLiteral, ReadLiteral, check_member_authority, checked_anchor,
    checked_element, checked_element_in, element_decoder_workspace_bytes, emit_validated_address,
    member_authority_bytes, restore_element,
};
use super::member_literal::{enum_text_workspace, read_enum_text};
use super::native_fact::{self, CheckedNativeFact, CheckedNativeSpelling};
use super::positions::{FieldwisePositions, PositionSlots};
use super::{
    CanonicalStoredMembers, CheckedStoredObjectModel, EmissionMode, SourceDocument,
    StoredPositions, StoredRootError,
};
use crate::codec::emission::declared_member_workspace_bytes;
use crate::codec::source::{
    ObservedCheckedString, checked_text_spelling_workspace_bytes,
    checked_text_validation_workspace_bytes,
};
use crate::codec::{CheckedSourceEvent, EmissionSink, ModelSourceError, SourceError};

type ContentError = <ClaimContent as SourceModel>::Error;
pub(super) type ValidatedContent<'source> = (
    StoredClaimDeclaration,
    ContentAddressSpellings<'source>,
    Option<CheckedNativeFact<'source>>,
);
type FieldReply<A, C, Value> = Result<Value, ModelSourceError<A, ContentError, Infallible, C>>;
type Compared<A, C> = Result<Option<Projection>, StoredRootError<A, ContentError, C>>;
pub(super) const ATTRIBUTION_SLOT: usize = 1;
const ANCHOR_SLOT: usize = 0;
const DECISION_SLOT: usize = 2;
const DEPENDENCIES_SLOT: usize = 3;
const DETAIL_SLOT: usize = 4;
const ELEMENT_SLOT: usize = 5;
const EVIDENCE_SLOT: usize = 6;
const PRODUCER_SLOT: usize = 7;
const SOURCE_SLOT: usize = 8;
pub(super) const VALUE_SLOT: usize = 9;
const NAME_MEMBERS: [&str; 3] = ["kind", "name", "role"];
const NAME_TEXT_SLOT: usize = 1;
const PRODUCER_MEMBERS: [&str; 2] = ["name", "version"];

/// Name coordinates from one checked Content observation.
#[derive(Clone, Copy)]
pub(super) struct CheckedName<'source> {
    fields: CheckedTextObject<3>,
    role: NameRole,
    text: NameText<'source>,
}

/// Positions and optional canonical spellings collected from the checked object.
#[derive(Clone, Copy)]
struct CheckedTextObject<const N: usize> {
    positions: [SourcePosition; N],
    widths: [Option<NonZeroU16>; N],
}

impl<const N: usize> CheckedTextObject<N> {
    fn spelling<'source>(
        &self,
        source: &'source [u8],
        index: usize,
        at: SourcePosition,
    ) -> Option<&'source [u8]> {
        let width = self.widths.get(index).copied().flatten()?;
        (self.positions.get(index) == Some(&at)).then_some(())?;
        source.get(at.value()..)?.get(..usize::from(width.get()))
    }
}

#[derive(Clone, Copy)]
enum NameText<'source> {
    Plain(&'source str),
    Checked(ObservedCheckedString<'source>),
}

impl<'source> CheckedName<'source> {
    pub(super) const fn identity_position(&self) -> SourcePosition {
        self.fields.positions[NAME_TEXT_SLOT]
    }

    pub(super) const fn role(&self) -> NameRole {
        self.role
    }

    pub(super) const fn plain_text(&self) -> Option<&'source str> {
        match self.text {
            NameText::Plain(text) => Some(text),
            NameText::Checked(_) => None,
        }
    }

    pub(super) const fn checked_text(&self) -> Option<&ObservedCheckedString<'source>> {
        match &self.text {
            NameText::Plain(_) => None,
            NameText::Checked(text) => Some(text),
        }
    }
}

/// Producer coordinates from one checked Content observation.
#[derive(Clone, Copy)]
pub(super) struct CheckedProducer {
    value: SourcePosition,
    fields: CheckedTextObject<2>,
}

impl CheckedProducer {
    pub(super) const fn identity_positions(&self) -> [SourcePosition; 3] {
        let [name, version] = self.fields.positions;
        [self.value, name, version]
    }

    pub(super) const fn name_position(&self) -> SourcePosition {
        self.fields.positions[0]
    }

    pub(super) const fn version_position(&self) -> SourcePosition {
        self.fields.positions[1]
    }

    pub(super) fn identity_text_extent(&self, slot: usize) -> Option<(SourcePosition, NonZeroU16)> {
        let position = *self.fields.positions.get(slot)?;
        let width = self.fields.widths.get(slot).copied().flatten()?;
        Some((position, width))
    }
}

/// Checked evidence detail and, when canonical, its original quoted extent.
#[derive(Clone, Copy)]
pub(super) struct CheckedDetail {
    pub(super) position: SourcePosition,
    canonical_width: Option<NonZeroU16>,
}

impl CheckedDetail {
    fn spelling(self, source: &[u8], position: SourcePosition) -> Option<&[u8]> {
        if self.position != position {
            return None;
        }
        let start = position.value();
        let end = start.checked_add(usize::from(self.canonical_width?.get()))?;
        source.get(start..end)
    }
}

/// Ordered Content positions with the normalization checked against the stored Claim identity.
pub(super) struct ContentComparison<'source, Positions> {
    positions: Positions,
    element: Element,
    anchor: Option<ImageAnchor>,
    class: SourceClass,
    evidence: EvidenceClass,
    name: Option<CheckedTextObject<3>>,
    detail: Option<CheckedDetail>,
    producer: Option<CheckedTextObject<2>>,
    native: Option<CheckedNativeSpelling<'source>>,
    attribution: Option<ValidatedAttribution<'source>>,
    proved_root_emitted: Cell<bool>,
    address_spellings: ContentAddressSpellings<'source>,
    omit_anchor: bool,
    normalizes_type: bool,
}

#[derive(Default)]
pub(super) struct ContentAddressSpellings<'source> {
    anchor: Option<AddressSpelling<'source>>,
    element: Option<AddressSpelling<'source>>,
}

impl ContentAddressSpellings<'_> {
    pub(super) fn retain_element_if_unchanged(&mut self, before: Element, after: Element) {
        if before != after {
            self.element = None;
        }
    }
}

impl<'source, Positions: FieldwisePositions<10> + Copy> ContentComparison<'source, Positions> {
    pub(super) const fn element(&self) -> &Element {
        &self.element
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each carrier is passed by position and charged by its own type"
    )]
    pub(super) fn new(
        positions: Positions,
        name: Option<&CheckedName<'source>>,
        detail: Option<CheckedDetail>,
        producer: Option<&CheckedProducer>,
        native: Option<CheckedNativeSpelling<'source>>,
        attribution: Option<ValidatedAttribution<'source>>,
        address_spellings: ContentAddressSpellings<'source>,
        inputs: StoredClaimIdentityInputs,
    ) -> Option<Self> {
        let (anchor, class, evidence) = inputs.stored_comparison_fields()?;
        Some(Self {
            positions,
            element: inputs.element(),
            anchor,
            class,
            evidence,
            name: name.map(|proof| proof.fields),
            detail,
            producer: producer.map(|proof| proof.fields),
            native,
            attribution,
            proved_root_emitted: Cell::new(false),
            address_spellings,
            omit_anchor: inputs.omits_anchor(),
            normalizes_type: inputs.normalizes_type(),
        })
    }

    pub(super) fn emit<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        claim: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        vacant_name: u64,
    ) -> Compared<A::Error, C> {
        // The root comparator has emitted this prefix. A gap after the colon
        // must still fail before any later content checkpoint can run.
        const CONTENT_PREFIX: &[u8] = br#"{"content":"#;
        self.proved_root_emitted.set(false);
        if self.normalizes_type {
            // The normalized value still goes through the checked emitter so its checkpoint
            // and admission refusals can precede a canonical comparison mismatch.
            return claim.emit_checked_object::<ClaimContent, 10>(0, mode, sink);
        }
        let Some(position) = claim.positions.get(0) else {
            return Ok(None);
        };
        let content_aligned = claim
            .document
            .bytes
            .get(claim.document.span().start..position.value())
            == Some(CONTENT_PREFIX);
        if self.native.is_some()
            && self.attribution.is_some()
            && self.producer.is_some()
            && content_aligned
            && claim
                .memory()
                .admission()
                .shares_live_and_source_admission()
            && let Some(projection) =
                self.emit_proved_spelling(claim, position, sink, vacant_name)?
        {
            return Ok(Some(projection));
        }
        let replay_failure =
            |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
                source: source.into(),
            };
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let name_workspace = declared_member_workspace_bytes().map_err(replay_failure)?;
        let bytes = Self::content_workspace::<A, C>(name_workspace).map_err(replay_failure)?;
        let frame = claim.memory().reserve(bytes);
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission {
                offset: position.value(),
                source,
            },
        })?;
        let members = CanonicalStoredMembers {
            document: claim.document,
            positions: &self.positions,
            context: StoredMemberContext::new(claim.context.depth() + 1, false),
        };
        let mut positions = self.positions;
        if self.omit_anchor || members.is_null(ANCHOR_SLOT) == Some(true) {
            positions.set(ANCHOR_SLOT, None);
        }
        if members.is_null(DECISION_SLOT) == Some(true) {
            positions.set(DECISION_SLOT, None);
        }
        if members.is_empty_array(DEPENDENCIES_SLOT) {
            positions.set(DEPENDENCIES_SLOT, None);
        }
        if members.is_null(DETAIL_SLOT) == Some(true) {
            positions.set(DETAIL_SLOT, None);
        }
        let members = CanonicalStoredMembers {
            positions: &positions,
            ..members
        };

        emit_selected_object(
            &members,
            &ClaimContent::MEMBERS,
            mode,
            sink,
            |members, index, mode, sink| {
                emit_member_payload(members, index, &mut frame, name_workspace, |frame| {
                    if let Some(spelling) = members.positions.get(index).and_then(|position| {
                        self.proved_class_spelling(members.document.bytes, index, position)
                    }) {
                        return emit_validated_text(
                            members,
                            index,
                            mode,
                            sink,
                            frame,
                            move |_, _| Some(spelling),
                        );
                    }
                    self.emit_content_member(members, index, mode, sink, frame)
                })
            },
        )
    }

    fn emit_content_member<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 10, C>,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
        frame: &mut MemoryReservation<'_, '_, A>,
    ) -> Compared<A::Error, C> {
        match (index, self.name.as_ref(), self.producer.as_ref()) {
            (ANCHOR_SLOT, _, _) => emit_validated_address(
                members,
                index,
                &self.anchor,
                self.address_spellings.anchor,
                mode,
                sink,
                ContentError::stored_anchor,
            ),
            (ATTRIBUTION_SLOT, _, _) => members
                .emit_checked_attribution(index, mode, sink, self.attribution.as_ref())
                .map_err(|source| source.map_domain(ContentError::stored_attribution)),
            (ELEMENT_SLOT, _, _) => emit_validated_address(
                members,
                index,
                &self.element,
                self.address_spellings.element,
                mode,
                sink,
                ContentError::stored_element,
            ),
            (DETAIL_SLOT, _, _) => match self.detail {
                Some(proof) if members.positions.get(index) == Some(proof.position) => {
                    emit_validated_text(members, index, mode, sink, frame, |source, position| {
                        proof.spelling(source, position)
                    })
                }
                _ => ClaimContent::emit_member(members, index, mode, sink),
            },
            (EVIDENCE_SLOT, _, _) => members.emit_validated_field(
                index,
                &self.evidence,
                mode,
                sink,
                ContentError::stored_evidence,
            ),
            (PRODUCER_SLOT, _, Some(positions)) => emit_validated_text_object::<Producer, A, C, 2>(
                members,
                index,
                positions,
                &PRODUCER_MEMBERS,
                ContentError::stored_producer,
                mode,
                sink,
            ),
            (SOURCE_SLOT, _, _) => members.emit_validated_field(
                index,
                &self.class,
                mode,
                sink,
                ContentError::stored_source,
            ),
            (VALUE_SLOT, Some(positions), _) => emit_validated_text_object::<FactValue, A, C, 3>(
                members,
                index,
                positions,
                &NAME_MEMBERS,
                ContentError::stored_value,
                mode,
                sink,
            ),
            (VALUE_SLOT, None, _) => {
                if let Some((native, position)) = self.native.zip(members.positions.get(index))
                    && native.covers(members.document.bytes, position)
                {
                    return native.emit(members.document, position, sink).map(Some);
                }
                ClaimContent::emit_member(members, index, mode, sink)
            }
            _ => ClaimContent::emit_member(members, index, mode, sink),
        }
    }

    fn content_workspace<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        name_workspace: u64,
    ) -> Result<u64, precision_wire_model::ProjectionError> {
        checked_workspace_size(
            name_workspace,
            &[
                size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 10, C>>(),
                size_of::<Positions>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
                validated_text_reply_bytes::<A, ContentError, C>(),
                size_of::<&Self>(),
                size_of::<&Element>(),
                size_of::<&Option<ImageAnchor>>(),
                size_of::<(&SourceClass, &EvidenceClass)>(),
                size_of::<Option<&CheckedTextObject<3>>>(),
                size_of::<Option<&CheckedTextObject<2>>>(),
                size_of::<Option<AddressSpelling<'_>>>(),
                size_of::<&mut MemoryReservation<'_, '_, A>>(),
                size_of::<&mut dyn EmissionSink>(),
                member_payload_handoff_bytes::<A>(),
            ],
        )
    }

    fn proved_class_spelling<'bytes>(
        &self,
        source: &'bytes [u8],
        index: usize,
        position: SourcePosition,
    ) -> Option<&'bytes [u8]> {
        let name = match index {
            EVIDENCE_SLOT => self.evidence.name(),
            SOURCE_SLOT => self.class.name(),
            _ => return None,
        };
        let mut spelling = CanonicalLiteral::new(source, position)?;
        spelling.literal_text(name)?;
        source.get(position.value()..spelling.end())
    }

    pub(super) fn into_suffix(self) -> (Element, bool) {
        (self.element, self.proved_root_emitted.into_inner())
    }

    fn proved_spelling_end(
        &self,
        source: &[u8],
        position: SourcePosition,
    ) -> Option<std::num::NonZeroUsize> {
        let [name, version] = self.producer?.positions;
        let attribution = self.attribution.as_ref()?;
        let native = self.native?;
        let mut cursor = CanonicalLiteral::new(source, position)?;
        cursor.take(b"{")?;
        if self.anchor.is_some() {
            cursor.take(b"\"anchor\":")?;
            let position = self.positions.get(ANCHOR_SLOT)?;
            cursor.take_proved(self.address_spellings.anchor?.at(source, position)?)?;
            cursor.take(b",")?;
        }
        cursor.take(b"\"attribution\":")?;
        attribution.take_canonical(source, &mut cursor)?;
        cursor.take(b",\"element\":")?;
        cursor.take_proved(
            self.address_spellings
                .element?
                .at(source, self.positions.get(ELEMENT_SLOT)?)?,
        )?;
        cursor.take(b",\"evidence\":")?;
        cursor.literal_text(self.evidence.name())?;
        cursor.take(b",\"producer\":{\"name\":")?;
        cursor.text(name, ProducerNameKind::MAX_BYTES)?;
        cursor.take(b",\"version\":")?;
        cursor.text(version, ProducerVersionKind::MAX_BYTES)?;
        cursor.take(b"},\"source\":")?;
        cursor.literal_text(self.class.name())?;
        cursor.take(b",\"value\":")?;
        cursor.take_proved(native.at(source, self.positions.get(VALUE_SLOT)?)?)?;
        cursor.take(b"}")?;
        std::num::NonZeroUsize::new(cursor.end())
    }

    fn emit_proved_spelling<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        claim: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
        position: SourcePosition,
        sink: &mut dyn EmissionSink,
        vacant_name: u64,
    ) -> Compared<A::Error, C> {
        let document = claim.document;
        let replay_failure =
            |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
                source: source.into(),
            };
        let (bytes, resident) = Self::spelling_study_bytes::<A, C>().map_err(replay_failure)?;
        let admission = document.memory.admission();
        let available = if admission.live_memory_admission_is_passive() {
            vacant_name.saturating_sub(size_of::<u64>() as u64)
        } else {
            0
        };
        // The parent has emitted the member name. Its synchronous call keeps
        // the name emitter's workspace vacant through spelling and authority.
        let frame = document.memory.reserve(bytes.saturating_sub(available));
        if projection_checkpoint().map_err(replay_failure)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission {
                offset: position.value(),
                source,
            },
        })?;
        let Some(after_content) = self.proved_spelling_end(document.bytes, position) else {
            return Ok(None);
        };
        let after_content = after_content.get();
        if !claim_suffix_is_canonical(claim, after_content) {
            return Ok(None);
        }
        let checkpoint = |member: SourcePosition| {
            check_member_authority::<ClaimContent, A, C>(document, member.value())
                .map_err(validation_failure)
        };
        let checkpoint_leaf = |member: Option<SourcePosition>| {
            member.map_or(Ok(ControlFlow::Continue(())), checkpoint)
        };
        for slot in 0..ClaimContent::MEMBERS.len() {
            let Some(member) = self.positions.get(slot) else {
                continue;
            };
            if checkpoint(member)?.is_break() {
                return Ok(Some(Projection::Stopped));
            }
            if slot == ATTRIBUTION_SLOT
                && let Some(attribution) = &self.attribution
                && (checkpoint_leaf(attribution.author_position())?.is_break()
                    || checkpoint_leaf(attribution.client_position())?.is_break()
                    || checkpoint_leaf(attribution.model_position())?.is_break())
            {
                return Ok(Some(Projection::Stopped));
            }
            if slot == PRODUCER_SLOT
                && let Some(producer) = &self.producer
            {
                let [name, version] = &producer.positions;
                if checkpoint(*name)?.is_break() || checkpoint(*version)?.is_break() {
                    return Ok(Some(Projection::Stopped));
                }
            }
        }
        let retained = resident.saturating_sub(available);
        let released = frame.shrink(frame.retained_bytes() - retained);
        debug_assert!(released);
        let Some(spelling) = document.bytes.get(position.value()..after_content) else {
            return Ok(None);
        };
        // The name workspace already admits the resident stream even when
        // its compact frame holds no separate debit.
        let emitted = if document
            .memory
            .admission()
            .live_memory_admission_is_passive()
            && (frame.has_unregistered_debit() || available != 0)
        {
            let vacant = available.saturating_sub(resident);
            native_fact::emit_admitted_bytes(spelling, document, position, sink, (frame, vacant))?
        } else {
            native_fact::emit_checked_bytes(spelling, document, position, sink)?
        };
        if emitted == Projection::Completed {
            self.proved_root_emitted.set(true);
        }
        Ok(Some(emitted))
    }

    fn spelling_study_bytes<A: ResourceAdmission + ?Sized, C: Error + 'static>()
    -> Result<(u64, u64), precision_wire_model::ProjectionError> {
        let scan = size_of::<CanonicalLiteral<'_>>()
            + CanonicalLiteral::text_workspace()
            + size_of::<(
                SourcePosition,
                Option<[SourcePosition; 2]>,
                Option<&ValidatedAttribution<'_>>,
                Option<CheckedNativeSpelling<'_>>,
            )>();
        let authority = member_authority_bytes::<ClaimContent, A, C>()
            + size_of::<(
                std::ops::Range<usize>,
                Option<SourcePosition>,
                Option<&ValidatedAttribution<'_>>,
            )>();
        let study = scan.max(authority).max(CLAIM_SUFFIX_PROOF_BYTES);
        let endpoint = size_of::<Option<std::num::NonZeroUsize>>();
        let bytes = checked_workspace_size(
            study as u64,
            &[
                endpoint,
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<(&Self, &mut dyn EmissionSink)>(),
            ],
        )?;
        // The end coordinate becomes a borrowed slice after the proof has retired.
        let widening = size_of::<&[u8]>() - endpoint;
        Ok((bytes, bytes - (study - widening) as u64))
    }
}

/// Emits a checked named object from its original validated text leaves in canonical order.
fn emit_validated_text_object<
    M: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    const N: usize,
>(
    content: &CanonicalStoredMembers<'_, '_, '_, '_, A, 10, C>,
    slot: usize,
    fields: &CheckedTextObject<N>,
    names: &[&str; N],
    domain: fn(M::Error) -> ContentError,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
) -> Compared<A::Error, C> {
    let Some(value) = content.positions.get(slot) else {
        return Ok(None);
    };
    let replay_failure =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let name_workspace = declared_member_workspace_bytes().map_err(replay_failure)?;
    let common = checked_workspace_size(
        0,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(
                &CheckedTextObject<N>,
                &[&str; N],
                fn(M::Error) -> ContentError,
                &mut dyn EmissionSink,
                EmissionMode,
            )>(),
        ],
    )
    .map_err(replay_failure)?;
    let entry = checked_workspace_size(
        common,
        &[
            size_of::<Result<ControlFlow<()>, ModelSourceError<A::Error, M::Error, Infallible, C>>>(
            ),
            size_of::<
                Result<ControlFlow<()>, ModelSourceError<A::Error, ContentError, Infallible, C>>,
            >(),
        ],
    )
    .map_err(replay_failure)?;
    let emission_base = common
        .checked_add(name_workspace)
        .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)
        .map_err(replay_failure)?;
    let emission = checked_workspace_size(
        emission_base,
        &[
            size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>>(),
            size_of::<StoredPositions<N>>(),
            validated_text_reply_bytes::<A, ContentError, C>(),
            size_of::<&mut MemoryReservation<'_, '_, A>>(),
            member_payload_handoff_bytes::<A>(),
        ],
    )
    .map_err(replay_failure)?;
    let peak = entry.max(emission);
    let frame = content.memory().reserve(peak);
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: content.document.span().start,
            source,
        },
    })?;
    if content
        .document
        .check_model_entry::<M, Infallible>(value.value())
        .map_err(|error| validation_failure(error.map_domain(domain)))?
        .is_break()
    {
        return Ok(Some(Projection::Stopped));
    }
    // The entry reply has been consumed before the member emitter is built.
    let released = frame.shrink(peak - emission);
    debug_assert!(released);
    let members = CanonicalStoredMembers {
        document: content.document,
        positions: &StoredPositions::from_slots(|slot| fields.positions.get(slot).copied()),
        context: StoredMemberContext::new(content.context.depth() + 1, false),
    };
    emit_selected_object(&members, names, mode, sink, |members, index, mode, sink| {
        emit_member_payload(members, index, &mut frame, name_workspace, |frame| {
            emit_validated_text(members, index, mode, sink, frame, |source, at| {
                fields.spelling(source, index, at)
            })
        })
    })
}

/// Collects the original declaration positions without another source traversal.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag records an independent state of the scan"
)]
pub(super) struct ContentObservation<'source, Positions> {
    fields: ObservedMembers<10, Positions>,
    attribution: AttributionObservation<'source>,
    name: ObservedMembers<3>,
    name_text: Option<NameText<'source>>,
    name_canonical_width: Option<NonZeroU16>,
    detail_text_valid: bool,
    detail_canonical_width: Option<NonZeroU16>,
    producer: ObservedMembers<2>,
    producer_text_valid: [bool; 2],
    producer_canonical_widths: [Option<NonZeroU16>; 2],
    in_content: bool,
    in_attribution: bool,
    in_producer: bool,
    in_value: bool,
}

impl<'source, Positions: FieldwisePositions<10>> ContentObservation<'source, Positions> {
    pub(super) fn new(bytes: &'source [u8]) -> Self {
        Self {
            fields: ObservedMembers::default(),
            attribution: AttributionObservation::new(bytes),
            name: ObservedMembers::default(),
            name_text: None,
            name_canonical_width: None,
            detail_text_valid: false,
            detail_canonical_width: None,
            producer: ObservedMembers::default(),
            producer_text_valid: [false; 2],
            producer_canonical_widths: [None; 2],
            in_content: false,
            in_attribution: false,
            in_producer: false,
            in_value: false,
        }
    }

    pub(super) fn scanner_workspace_bytes() -> usize {
        let spelling = checked_text_spelling_workspace_bytes()
            + size_of::<(&mut Self, &[u8], &CheckedSourceEvent<'_>)>()
            + size_of::<Option<usize>>()
            + size_of::<&mut Option<NonZeroU16>>();
        spelling.max(AttributionObservation::workspace_bytes())
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "the producer cursor returns one of the producer member slots"
    )]
    pub(super) fn observe(&mut self, bytes: &[u8], event: &CheckedSourceEvent<'source>) {
        if event.depth == 1 && event.member_name {
            self.in_content = self.fields.start().is_none()
                && bytes.get(event.span.clone()) == Some(b"\"content\"");
            return;
        }
        if !self.in_content || self.fields.rejected {
            return;
        }
        if event.depth == 1
            && matches!(event.token, justjson::CheckedToken::Object)
            && self.fields.start().is_none()
        {
            self.fields.set_start(SourcePosition::new(event.span.start));
        }
        if event.depth == 2 {
            if self.fields.observe(bytes, event, &ClaimContent::MEMBERS) == Some(DETAIL_SLOT)
                && !event.member_name
            {
                self.detail_text_valid = observe_leaf::<EvidenceDetailKind>(
                    bytes,
                    event,
                    &mut self.detail_canonical_width,
                );
            }
            if event.member_name {
                let slot = self.fields.pending_slot();
                self.in_attribution = slot == Some(ATTRIBUTION_SLOT);
                self.in_producer = slot == Some(PRODUCER_SLOT);
                self.in_value = slot == Some(VALUE_SLOT);
            } else if matches!(event.token, justjson::CheckedToken::Object) {
                if self.in_value && self.name.start().is_none() {
                    self.name.set_start(SourcePosition::new(event.span.start));
                }
                if self.in_producer && self.producer.start().is_none() {
                    self.producer
                        .set_start(SourcePosition::new(event.span.start));
                }
            }
        }
        if self.in_attribution {
            self.attribution.observe(event);
        }
        if self.in_producer
            && event.depth == 3
            && let Some(slot) = self.producer.observe(bytes, event, &PRODUCER_MEMBERS)
        {
            let width = &mut self.producer_canonical_widths[slot];
            self.producer_text_valid[slot] = match slot {
                0 => observe_leaf::<ProducerNameKind>(bytes, event, width),
                _ => observe_leaf::<ProducerVersionKind>(bytes, event, width),
            };
        }
        if self.in_value
            && event.depth == 3
            && self.name.observe(bytes, event, &NAME_MEMBERS) == Some(NAME_TEXT_SLOT)
        {
            self.name_text =
                if observe_leaf::<SymbolNameKind>(bytes, event, &mut self.name_canonical_width)
                    && let justjson::CheckedToken::String(text) = &event.token
                {
                    let width = event.span.len();
                    // Each JSON escape is longer than its decoded UTF-8. Equal
                    // widths, apart from quotes, prove the original plain slice.
                    let source = self.attribution.source();
                    let plain = if width.checked_sub(2) == Some(text.decoded_len()) {
                        source.get(event.span.clone()).and_then(|token| {
                            let [b'"', body @ .., b'"'] = token else {
                                return None;
                            };
                            std::str::from_utf8(body).ok()
                        })
                    } else {
                        None
                    };
                    plain.map(NameText::Plain).or_else(|| {
                        ObservedCheckedString::from_event(source, event).map(NameText::Checked)
                    })
                } else {
                    None
                };
        }
    }

    pub(super) fn for_member(&self, start: SourcePosition) -> Option<&Positions> {
        const REQUIRED: [usize; 6] = [
            ATTRIBUTION_SLOT,
            ELEMENT_SLOT,
            EVIDENCE_SLOT,
            PRODUCER_SLOT,
            SOURCE_SLOT,
            VALUE_SLOT,
        ];
        self.fields.positions_at(start).filter(|positions| {
            REQUIRED
                .into_iter()
                .all(|slot| positions.get(slot).is_some())
        })
    }

    pub(super) fn has_no_observed_name_or_detail(&self) -> bool {
        self.name_text.is_none() && !self.detail_text_valid
    }

    pub(super) fn prove_producer<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        document: &SourceDocument<'_, '_, '_, A, C>,
        positions: &Positions,
    ) -> Option<CheckedProducer> {
        let source = self.attribution.source();
        if self.producer_text_valid != [true; 2] || !std::ptr::eq(source, document.bytes) {
            return None;
        }
        let value = positions.get(PRODUCER_SLOT)?;
        let positions = self.producer.positions_at(value)?;
        let (name, version) = (positions.get(0)?, positions.get(1)?);
        let fields = CheckedTextObject {
            positions: [name, version],
            widths: self.producer_canonical_widths,
        };
        Some(CheckedProducer { value, fields })
    }

    pub(super) fn prove_attribution<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        document: &SourceDocument<'_, '_, '_, A, C>,
        positions: &Positions,
    ) -> Option<ValidatedAttribution<'source>> {
        self.attribution
            .prove(document, positions.get(ATTRIBUTION_SLOT)?)
    }

    /// Binds a validated detail to its original position in this exact parsed content.
    pub(super) fn prove_detail(
        &self,
        bytes: &[u8],
        positions: &Positions,
    ) -> Option<CheckedDetail> {
        if !self.detail_text_valid || !std::ptr::eq(self.attribution.source(), bytes) {
            return None;
        }
        Some(CheckedDetail {
            position: positions.get(DETAIL_SLOT)?,
            canonical_width: self.detail_canonical_width,
        })
    }

    /// Admits the temporary state for inspecting the observed Name fields.
    pub(super) const fn name_workspace_bytes<A: ResourceAdmission + ?Sized, C: Error + 'static>()
    -> usize {
        checked_text_validation_workspace_bytes()
            + size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>>()
            + size_of::<Option<CheckedName<'_>>>()
            + size_of::<StoredPositions<3>>()
            + size_of::<(CheckedTextObject<3>, NameRole, SourcePosition)>()
            + size_of::<(&Self, &SourceDocument<'_, '_, '_, A, C>, &Positions)>()
    }

    /// Proves the complete named declaration and bounded text from the checked parse.
    pub(super) fn prove_name<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        &self,
        document: &SourceDocument<'_, '_, '_, A, C>,
        positions: &Positions,
    ) -> Option<CheckedName<'source>> {
        let source = self.attribution.source();
        if !std::ptr::eq(source, document.bytes) {
            return None;
        }
        let text = self.name_text?;
        let value = positions.get(VALUE_SLOT)?;
        let positions = self.name.positions_at(value)?;
        let (kind, name, role) = (positions.get(0)?, positions.get(1)?, positions.get(2)?);
        let members = CanonicalStoredMembers {
            document,
            positions,
            context: StoredMemberContext::new(3, false),
        };
        if !members.has_text(0, FactKind::Name.name()) {
            return None;
        }
        let name_role = [NameRole::Primary, NameRole::Alias]
            .into_iter()
            .find(|role| members.has_text(2, role.name()))?;
        let fields = CheckedTextObject {
            positions: [kind, name, role],
            widths: [None, self.name_canonical_width, None],
        };
        Some(CheckedName {
            fields,
            role: name_role,
            text,
        })
    }
}

/// Validates fields in source order and fills the admitted destination only on completion.
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub(super) fn validate_content_fields<
    'source,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    positions: &impl PositionSlots<10>,
    content: SourcePosition,
    attribution: Option<&ValidatedAttribution<'_>>,
    name_role: Option<NameRole>,
    detail: Option<SourcePosition>,
    producer: Option<&CheckedProducer>,
    destination: (
        &mut Option<ValidatedContent<'source>>,
        &mut MemoryReservation<'_, 'resources, A>,
    ),
) -> FieldReply<A::Error, C, ControlFlow<()>> {
    if positions.get(ANCHOR_SLOT).is_none()
        && attribution.is_some()
        && let Some(position) = positions.get(ATTRIBUTION_SLOT)
    {
        if validate_leading_attribution(document, position)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        return validate_content_fields_after_selection::<A, C, ()>(
            document,
            positions,
            content,
            attribution,
            name_role,
            detail,
            producer,
            destination,
            DECISION_SLOT,
        );
    }
    validate_content_fields_after_selection::<A, C, Option<ImageAnchor>>(
        document,
        positions,
        content,
        attribution,
        name_role,
        detail,
        producer,
        destination,
        0,
    )
}

trait ContentAnchorSlot: Default {
    fn retain(&mut self, anchor: Option<ImageAnchor>) -> Option<()>;
    fn into_anchor(self) -> Option<ImageAnchor>;
}

impl ContentAnchorSlot for () {
    fn retain(&mut self, anchor: Option<ImageAnchor>) -> Option<()> {
        anchor.is_none().then_some(())
    }

    fn into_anchor(self) -> Option<ImageAnchor> {
        None
    }
}

impl ContentAnchorSlot for Option<ImageAnchor> {
    fn retain(&mut self, anchor: Option<ImageAnchor>) -> Option<()> {
        *self = anchor;
        Some(())
    }

    fn into_anchor(self) -> Option<ImageAnchor> {
        self
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
#[expect(
    clippy::unreachable,
    reason = "the observed content has the declared slots"
)]
fn validate_content_fields_after_selection<
    'source,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Anchor: ContentAnchorSlot,
>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    positions: &impl PositionSlots<10>,
    content: SourcePosition,
    attribution: Option<&ValidatedAttribution<'_>>,
    name_role: Option<NameRole>,
    detail: Option<SourcePosition>,
    producer: Option<&CheckedProducer>,
    destination: (
        &mut Option<ValidatedContent<'source>>,
        &mut MemoryReservation<'_, 'resources, A>,
    ),
    mut first: usize,
) -> FieldReply<A::Error, C, ControlFlow<()>> {
    // The decoder fills the reply before the validated fields exist. The
    // Element and its spelling move from that reply into their typed fields.
    type EarlyElement<'value> = ControlFlow<(), Option<CheckedLiteral<'value, Element>>>;
    let (destination, destination_frame) = destination;
    let early_element = if first == DECISION_SLOT
        && (DECISION_SLOT..ELEMENT_SLOT).all(|slot| positions.get(slot).is_none())
    {
        positions.get(ELEMENT_SLOT)
    } else {
        None
    };
    let admitting = size_of::<Result<(), A::Error>>()
        + size_of::<
            Result<ControlFlow<()>, precision_wire_model::ModelProjectionError<ContentError>>,
        >();
    let classification_scratch = (enum_text_workspace::<EvidenceClass>()
        .max(enum_text_workspace::<SourceClass>())
        + size_of::<Option<&[u8]>>())
    .max(member_authority_bytes::<EvidenceClass, A, C>())
    .max(member_authority_bytes::<SourceClass, A, C>());
    let classifications = classification_scratch
        + size_of::<(
            SourcePosition,
            &SourceDocument<'_, '_, '_, A, C>,
            fn(<EvidenceClass as SourceModel>::Error) -> ContentError,
            ReadLiteral<EvidenceClass>,
        )>()
        + size_of::<Option<EvidenceClass>>().max(size_of::<Option<SourceClass>>());
    let field_phase = size_of::<FieldReply<A::Error, C, Option<Projection>>>()
        .max(size_of::<
            FieldReply<A::Error, C, ControlFlow<(), Option<Element>>>,
        >())
        .max(size_of::<
            FieldReply<A::Error, C, ControlFlow<(), Option<ImageAnchor>>>,
        >())
        .max(classifications)
        .max(admitting);
    let finishing = admitting.max(size_of::<FieldReply<A::Error, C, ControlFlow<()>>>());
    let detail_coordinate = size_of::<Option<SourcePosition>>();
    let early_state = size_of::<(usize, usize, Option<SourcePosition>)>();
    let fixed_state = size_of::<(usize, usize, bool)>();
    let field_cursor = size_of::<(usize, usize, SourcePosition)>();
    let common = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<&SourceDocument<'source, '_, '_, A, C>>(),
            size_of::<&mut Option<ValidatedContent<'source>>>(),
            size_of::<&mut MemoryReservation<'_, '_, A>>(),
            detail_coordinate,
        ],
    )
    .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
    let opening = precision_wire_model::checked_workspace_size(common, &[early_state])
        .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
    let element_fields = size_of::<(Option<Element>, ContentAddressSpellings<'source>)>();
    let retained =
        precision_wire_model::checked_workspace_size(common, &[element_fields, fixed_state])
            .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
    let bytes = precision_wire_model::checked_workspace_size(
        retained,
        &[
            size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 1, C>>(),
            size_of::<StoredPositions<1>>(),
            field_phase,
            size_of::<Anchor>(),
            size_of::<Option<SourceClass>>(),
            size_of::<Option<EvidenceClass>>(),
            size_of::<std::ops::Range<usize>>(),
            field_cursor,
        ],
    )
    .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
    let early_reply = size_of::<
        Result<
            EarlyElement<'source>,
            ModelSourceError<A::Error, <Element as SourceModel>::Error, Infallible, C>,
        >,
    >()
    .max(size_of::<FieldReply<A::Error, C, EarlyElement<'source>>>());
    let initial_bytes = if early_element.is_some() {
        let received = size_of::<(Option<Element>, ContentAddressSpellings<'source>, bool)>();
        precision_wire_model::checked_workspace_size(
            opening,
            &[early_reply.max(admitting).max(received)],
        )
        .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?
    } else {
        bytes
    };
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = document.memory.reserve(initial_bytes);
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: content.value(),
            source,
        },
    })?;
    // The omitted fields are typed None or an empty dependency sequence.
    let mut ordinal = usize::from(first != 0);
    let (mut element, mut address_spellings, used_early_element) = if let Some(position) =
        early_element
    {
        let checked = precision_wire_model::with_source_occurrence(ordinal, || {
            checked_element_in(document, position, (&frame, early_reply))
        })
        .map_err(|error| {
            error
                .map_domain(|source| ContentError::stored_element(source).at_stored_member(ordinal))
        })?;
        match checked {
            ControlFlow::Continue(Some(CheckedLiteral { value, spelling })) => {
                first = EVIDENCE_SLOT;
                ordinal += 1;
                (
                    Some(value),
                    ContentAddressSpellings {
                        anchor: None,
                        element: Some(spelling),
                    },
                    true,
                )
            }
            // The same field still needs its typed fallback at the original ordinal.
            ControlFlow::Continue(None) => {
                first = ELEMENT_SLOT;
                (None, ContentAddressSpellings::default(), true)
            }
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    } else {
        (None, ContentAddressSpellings::default(), false)
    };
    if used_early_element {
        if initial_bytes > bytes {
            let released = frame.shrink(initial_bytes - bytes);
            debug_assert!(released);
        } else {
            let admitted = frame.grow(bytes - initial_bytes);
            if model_projection_checkpoint::<ContentError>()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(|source| ModelSourceError::Source {
                source: SourceError::Admission {
                    offset: content.value(),
                    source,
                },
            })?;
        }
    }
    let mut anchor = Anchor::default();
    let mut class = None;
    let mut evidence = None;
    for slot in first..VALUE_SLOT {
        if let Some(position) = positions.get(slot) {
            let member = CanonicalStoredMembers {
                document,
                positions: &StoredPositions::<1>::from_slots(|_| Some(position)),
                context: StoredMemberContext::new(2, false),
            };
            let checked = precision_wire_model::with_source_occurrence(ordinal, || match slot {
                ANCHOR_SLOT => {
                    let checked = checked_anchor(document, position)
                        .map_err(|error| error.map_domain(ContentError::stored_anchor))?;
                    let checked = match checked {
                        ControlFlow::Continue(Some(anchor)) => {
                            address_spellings.anchor = Some(anchor.spelling);
                            ControlFlow::Continue(anchor.value)
                        }
                        ControlFlow::Continue(None) => member
                            .read_checked_field::<Option<ImageAnchor>, _, _>(
                                0,
                                position.value(),
                                ContentError::stored_anchor,
                                Option::<ImageAnchor>::construct_direct,
                            )?,
                        ControlFlow::Break(()) => ControlFlow::Break(()),
                    };
                    Ok(Some(match checked {
                        ControlFlow::Continue(value) => {
                            anchor.retain(value).ok_or(ModelSourceError::Source {
                                source: SourceError::UnreportedTypedFailure,
                            })?;
                            Projection::Completed
                        }
                        ControlFlow::Break(()) => Projection::Stopped,
                    }))
                }
                ATTRIBUTION_SLOT if attribution.is_some() => {
                    check_attribution(document, position).map(|flow| Some(Projection::from(flow)))
                }
                ATTRIBUTION_SLOT => member.validate_checked_field::<TrackedAttribution, _>(
                    0,
                    ContentError::stored_attribution,
                ),
                DECISION_SLOT => member.validate_checked_field::<Option<ClaimDecision>, _>(
                    0,
                    ContentError::stored_decision,
                ),
                DEPENDENCIES_SLOT => member.validate_checked_field::<Vec<FactKey>, _>(
                    0,
                    ContentError::stored_dependencies,
                ),
                DETAIL_SLOT if detail == Some(position) => {
                    validate_observed_detail(document, position, &mut frame)
                        .map(|flow| Some(Projection::from(flow)))
                }
                DETAIL_SLOT => member.validate_checked_field::<Option<EvidenceDetail>, _>(
                    0,
                    ContentError::stored_detail,
                ),
                ELEMENT_SLOT => {
                    let checked = if used_early_element {
                        ControlFlow::Continue(None)
                    } else {
                        checked_element(document, position)
                            .map_err(|error| error.map_domain(ContentError::stored_element))?
                    };
                    let checked = match checked {
                        ControlFlow::Continue(Some(element)) => {
                            address_spellings.element = Some(element.spelling);
                            ControlFlow::Continue(element.value)
                        }
                        ControlFlow::Continue(None) => member.read_checked_field::<Element, _, _>(
                            0,
                            position.value(),
                            ContentError::stored_element,
                            Element::construct_direct,
                        )?,
                        ControlFlow::Break(()) => ControlFlow::Break(()),
                    };
                    Ok(Some(retain_field(checked, &mut element)))
                }
                EVIDENCE_SLOT => read_classification::<EvidenceClass, A, C>(
                    &member,
                    position,
                    ContentError::stored_evidence,
                    read_evidence_class,
                )
                .map(|checked| Some(retain_field(checked, &mut evidence))),
                PRODUCER_SLOT if producer.is_some() => document
                    .check_model_entry::<Producer, Infallible>(position.value())
                    .map(|flow| Some(Projection::from(flow)))
                    .map_err(|error| error.map_domain(ContentError::stored_producer)),
                PRODUCER_SLOT => {
                    member.validate_checked_field::<Producer, _>(0, ContentError::stored_producer)
                }
                SOURCE_SLOT => read_classification::<SourceClass, A, C>(
                    &member,
                    position,
                    ContentError::stored_source,
                    read_source_class,
                )
                .map(|checked| Some(retain_field(checked, &mut class))),
                _ => unreachable!("the observed content has the declared slots"),
            })
            .map_err(|error| error.map_domain(|source| source.at_stored_member(ordinal)))?;
            match checked {
                Some(Projection::Completed) => ordinal += 1,
                Some(Projection::Stopped) => return Ok(ControlFlow::Break(())),
                None => {
                    return Err(ModelSourceError::Source {
                        source: SourceError::UnreportedTypedFailure,
                    });
                }
            }
        }
    }
    let (Some(element), Some(class), Some(evidence)) = (element, class, evidence) else {
        return Err(ModelSourceError::Source {
            source: SourceError::UnreportedTypedFailure,
        });
    };
    let position = positions.get(VALUE_SLOT).ok_or(ModelSourceError::Source {
        source: SourceError::UnreportedTypedFailure,
    })?;
    // The fixed-field loop, its reply and the one-member table are no longer
    // needed. The scanner extends this guard and returns the proof or the
    // original refusal in the same field reply.
    let fixed_field_loop = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 1, C>>()
        + size_of::<StoredPositions<1>>()
        + fixed_state
        + field_cursor
        + size_of::<std::ops::Range<usize>>()
        + field_phase;
    let value_phase =
        size_of::<FieldReply<A::Error, C, ControlFlow<(), Option<CheckedNativeFact<'source>>>>>()
            .max(finishing);
    let value_bytes = precision_wire_model::checked_workspace_size(
        value_phase as u64,
        &[size_of::<(SourcePosition, usize)>()],
    )
    .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
    // The detail coordinate has been consumed by the fixed-field walk.
    let released = frame.shrink((fixed_field_loop + detail_coordinate - admitting) as u64);
    debug_assert!(released);
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let admitted = frame.grow(value_bytes - admitting as u64);
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: position.value(),
            source,
        },
    })?;
    let (element, address_spellings, native) = if size_of::<Anchor>() == 0
        && address_spellings.element.is_some()
        && document
            .memory
            .admission()
            .live_memory_admission_is_passive()
        && frame.has_unregistered_debit()
    {
        const RETIRED: usize = size_of::<Element>() + size_of::<ContentAddressSpellings<'_>>();
        // The literal and its typed value have already passed the original
        // field checks. The immutable declaration keeps their coordinates.
        // Neither the value nor its presentation is needed by the fact walk.
        #[expect(
            clippy::drop_non_drop,
            reason = "the spellings end here, before their charge is released"
        )]
        drop(address_spellings);
        let released = frame.shrink(RETIRED as u64);
        debug_assert!(released);
        let ControlFlow::Continue(native) = validate_content_value_in(
            document,
            position,
            ordinal,
            name_role,
            &mut frame,
            value_phase,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let handoff_bytes = (admitting + size_of::<Option<CheckedNativeFact<'source>>>())
            .saturating_sub(value_phase);
        let element_at = positions
            .get(ELEMENT_SLOT)
            .ok_or(ModelSourceError::Source {
                source: SourceError::UnreportedTypedFailure,
            })?;
        let vacant = value_phase.saturating_sub(size_of::<Option<CheckedNativeFact<'_>>>());
        let decoder =
            element_decoder_workspace_bytes().max(size_of::<Option<CheckedLiteral<'_, Element>>>());
        let recovering = checked_workspace_size(
            decoder.max(admitting) as u64,
            &[size_of::<(&[u8], SourcePosition)>()],
        )
        .map_err(ModelProjectionError::<ContentError>::from)?;
        // The reconstruction and transfer use this result slot in turn.
        // Keep the original transfer checkpoint for both phases.
        let resident = RETIRED + handoff_bytes;
        let extra = recovering
            .saturating_sub(vacant as u64)
            .max(resident as u64);
        let admitted = frame.grow(extra);
        if model_projection_checkpoint::<ContentError>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission {
                offset: content.value(),
                source,
            },
        })?;
        let restored = document
            .bytes
            .get(element_at.value()..)
            .and_then(restore_element)
            .ok_or(ModelSourceError::Source {
                source: SourceError::UnreportedTypedFailure,
            })?;
        let released = frame.shrink(extra - resident as u64);
        debug_assert!(released);
        (
            restored.value,
            ContentAddressSpellings {
                element: Some(restored.spelling),
                anchor: None,
            },
            native,
        )
    } else {
        let ControlFlow::Continue(native) = validate_content_value_in(
            document,
            position,
            ordinal,
            name_role,
            &mut frame,
            value_phase,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let handoff_bytes = (admitting + size_of::<Option<CheckedNativeFact<'source>>>())
            .saturating_sub(value_phase);
        let admitted = frame.grow(handoff_bytes as u64);
        if model_projection_checkpoint::<ContentError>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission {
                offset: content.value(),
                source,
            },
        })?;
        (element, address_spellings, native)
    };
    // Both guards stay live through the following checkpoint. Move the
    // already admitted fields into the destination's ownership before
    // constructing its complete checked declaration.
    let payload = size_of_val(&element)
        + size_of_val(&anchor)
        + size_of_val(&class)
        + size_of_val(&evidence)
        + size_of_val(&address_spellings)
        + size_of_val(&native);
    let admitted = destination_frame.grow_from(
        &mut frame,
        size_of::<Option<ValidatedContent<'source>>>() as u64,
        payload as u64,
    );
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: content.value(),
            source,
        },
    })?;
    let member_bytes = |slot| {
        positions
            .get(slot)
            .and_then(|position| document.bytes.get(position.value()..))
    };
    *destination = Some((
        StoredClaimDeclaration {
            element,
            anchor: anchor.into_anchor(),
            class,
            evidence,
            name_role,
            attribution: attribution.map(ValidatedAttribution::identity),
            detail_present: member_bytes(DETAIL_SLOT)
                .is_some_and(|bytes| !bytes.starts_with(b"null")),
            dependencies_empty: positions.get(DEPENDENCIES_SLOT).is_none()
                || member_bytes(DEPENDENCIES_SLOT).is_some_and(|bytes| bytes.starts_with(b"[]")),
            decision_present: member_bytes(DECISION_SLOT)
                .is_some_and(|bytes| !bytes.starts_with(b"null")),
        },
        address_spellings,
        native,
    ));
    Ok(ControlFlow::Continue(()))
}

fn validate_content_value_in<
    'source,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    position: SourcePosition,
    ordinal: usize,
    name_role: Option<NameRole>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
    value_phase: usize,
) -> FieldReply<A::Error, C, ControlFlow<(), Option<CheckedNativeFact<'source>>>> {
    let checked = precision_wire_model::with_source_occurrence(ordinal, || {
        if name_role.is_some() {
            return document
                .check_model_entry::<FactValue, Infallible>(position.value())
                .map(|flow| flow.map_continue(|()| None))
                .map_err(|error| error.map_domain(ContentError::stored_value));
        }
        let checked = native_fact::validate(document, position, frame)?;
        if !matches!(checked, ControlFlow::Continue(None)) {
            return Ok(checked);
        }
        let fallback_members = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 1, C>>()
            + size_of::<StoredPositions<1>>();
        let fallback_reply =
            size_of::<FieldReply<A::Error, C, Option<Projection>>>().saturating_sub(value_phase);
        let fallback_bytes =
            precision_wire_model::checked_workspace_size(0, &[fallback_members, fallback_reply])
                .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
        let admitted = frame.grow(fallback_bytes);
        if model_projection_checkpoint::<ContentError>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission {
                offset: position.value(),
                source,
            },
        })?;
        let member = CanonicalStoredMembers {
            document,
            positions: &StoredPositions::<1>::from_slots(|_| Some(position)),
            context: StoredMemberContext::new(2, false),
        };
        let validated =
            member.validate_checked_field::<FactValue, _>(0, ContentError::stored_value)?;
        let flow = match validated {
            Some(Projection::Completed) => ControlFlow::Continue(None),
            Some(Projection::Stopped) => ControlFlow::Break(()),
            None => {
                return Err(ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                });
            }
        };
        let released = frame.shrink(fallback_bytes);
        debug_assert!(released);
        Ok(flow)
    })
    .map_err(|error| error.map_domain(|source| source.at_stored_member(ordinal)));
    if matches!(&checked, Ok(ControlFlow::Continue(_))) {
        // The value's start and original occurrence are consumed before
        // the proof is transferred into the complete declaration.
        let retired = frame.shrink(size_of::<(SourcePosition, usize)>() as u64);
        debug_assert!(retired);
    }
    checked
}

fn validate_observed_detail<'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, 'resources, A, C>,
    position: SourcePosition,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> FieldReply<A::Error, C, ControlFlow<()>> {
    type Detail = Option<EvidenceDetail>;
    type DetailError = <Detail as SourceModel>::Error;
    let execute = size_of::<Option<Result<(), DetailError>>>()
        + size_of::<Result<ControlFlow<()>, DetailError>>()
        + size_of::<&SourceContext<'_>>()
        + size_of::<bool>();
    // The grammar pass established the unchanged text predicate. The source
    // provider still owns admission of this model event and its receipt.
    document
        .with_proved_member::<Detail, _>(position, frame, execute, |context| {
            context.with_local_scratch(execute as u64, || Ok(()), ModelProjectionError::from)
        })
        .map_err(|error| error.map_domain(ContentError::stored_detail))
}

fn validate_leading_attribution<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    position: SourcePosition,
) -> FieldReply<A::Error, C, ControlFlow<()>> {
    // With no preceding anchor, this observed leaf does not need the later
    // subject, classification or value result slots to enter its original checkpoint.
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<FieldReply<A::Error, C, ControlFlow<()>>>(),
            size_of::<
                Result<
                    ControlFlow<()>,
                    ModelSourceError<
                        A::Error,
                        <TrackedAttribution as SourceModel>::Error,
                        Infallible,
                        C,
                    >,
                >,
            >(),
            size_of::<(&SourceDocument<'_, '_, '_, A, C>, SourcePosition)>(),
        ],
    )
    .map_err(precision_wire_model::ModelProjectionError::<ContentError>::from)?;
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = document.memory.reserve(bytes);
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: position.value(),
            source,
        },
    })?;
    precision_wire_model::with_source_occurrence(0, || check_attribution(document, position))
        .map_err(|error| error.map_domain(|source| source.at_stored_member(0)))
}

fn check_attribution<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    position: SourcePosition,
) -> FieldReply<A::Error, C, ControlFlow<()>> {
    document
        .check_model_entry::<TrackedAttribution, Infallible>(position.value())
        .map_err(|error| error.map_domain(ContentError::stored_attribution))
}

fn retain_field<T: Copy>(checked: ControlFlow<(), T>, target: &mut Option<T>) -> Projection {
    match checked {
        ControlFlow::Continue(value) => {
            *target = Some(value);
            Projection::Completed
        }
        ControlFlow::Break(()) => Projection::Stopped,
    }
}

/// Reads a quoted classification at the exact value selected by the checked object pass.
/// The caller's field phase admits the literal lookup and the original model authority.
fn read_classification<M, A, C>(
    member: &CanonicalStoredMembers<'_, '_, '_, '_, A, 1, C>,
    position: SourcePosition,
    map_domain: fn(M::Error) -> ContentError,
    read: ReadLiteral<M>,
) -> FieldReply<A::Error, C, ControlFlow<(), M>>
where
    M: SourceConstruction<Value = M> + Copy,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let document = member.document;
    let value = document
        .bytes
        .get(position.value()..)
        .and_then(read)
        .map(|(value, _)| value);
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let Some(value) = value else {
        return member.read_checked_field::<M, _, _>(
            0,
            position.value(),
            map_domain,
            M::construct_direct,
        );
    };
    let checked = check_member_authority::<M, A, C>(document, position.value())
        .map_err(|error| error.map_domain(map_domain))?;
    if model_projection_checkpoint::<ContentError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(checked.map_continue(|()| value))
}

fn read_evidence_class(bytes: &[u8]) -> Option<(EvidenceClass, &[u8])> {
    read_enum_text(
        bytes,
        &[
            EvidenceClass::Exact,
            EvidenceClass::Reanchored,
            EvidenceClass::Unanchored,
        ],
        EvidenceClass::name,
    )
}

fn read_source_class(bytes: &[u8]) -> Option<(SourceClass, &[u8])> {
    read_enum_text(bytes, &SourceClass::ALL, SourceClass::name)
}

impl CheckedStoredObjectModel<10> for ClaimContent {
    const MEMBERS: [&'static str; 10] = [
        "anchor",
        "attribution",
        "decision",
        "dependencies",
        "detail",
        "element",
        "evidence",
        "producer",
        "source",
        "value",
    ];

    fn accepts_declared_layout<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 10, C>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>> {
        // The full model decides whether a present anchor is redundant. Optional defaults
        // present in the input also need the whole model's omission rules.
        if members.is_null(0).is_some()
            || members.is_null(DECISION_SLOT) == Some(true)
            || members.is_empty_array(DEPENDENCIES_SLOT)
            || members.is_null(DETAIL_SLOT) == Some(true)
        {
            return Ok(ControlFlow::Continue(false));
        }
        let ControlFlow::Continue(data_type) =
            members.has_literal_text(VALUE_SLOT, &["kind"], FactKind::DataType.name())?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !data_type {
            return Ok(ControlFlow::Continue(true));
        }
        // The whole model normalizes some prototype wrappers to assigned types. An escaped
        // discriminator already differs from its independently emitted literal spelling.
        members
            .has_literal_text(VALUE_SLOT, &["assertion", "component"], "prototype")
            .map(|flow| flow.map_continue(|prototype| !prototype))
    }

    fn emit_member<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 10, C>,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Self::Error, C>> {
        match index {
            0 => members.emit_checked_field::<Option<ImageAnchor>, _>(
                index,
                mode,
                sink,
                ContentError::stored_anchor,
            ),
            1 => members
                .emit_checked_attribution(index, mode, sink, None)
                .map_err(|source| source.map_domain(ContentError::stored_attribution)),
            DECISION_SLOT => members.emit_checked_field::<Option<ClaimDecision>, _>(
                index,
                mode,
                sink,
                ContentError::stored_decision,
            ),
            DEPENDENCIES_SLOT => members.emit_checked_field::<Vec<FactKey>, _>(
                index,
                mode,
                sink,
                ContentError::stored_dependencies,
            ),
            DETAIL_SLOT => members.emit_checked_field::<Option<EvidenceDetail>, _>(
                index,
                mode,
                sink,
                ContentError::stored_detail,
            ),
            ELEMENT_SLOT => members.emit_checked_field::<Element, _>(
                index,
                mode,
                sink,
                ContentError::stored_element,
            ),
            EVIDENCE_SLOT => members.emit_checked_field::<EvidenceClass, _>(
                index,
                mode,
                sink,
                ContentError::stored_evidence,
            ),
            7 => members.emit_checked_field::<Producer, _>(
                index,
                mode,
                sink,
                ContentError::stored_producer,
            ),
            SOURCE_SLOT => members.emit_checked_field::<SourceClass, _>(
                index,
                mode,
                sink,
                ContentError::stored_source,
            ),
            VALUE_SLOT => members.emit_checked_field::<FactValue, _>(
                index,
                mode,
                sink,
                ContentError::stored_value,
            ),
            _ => Ok(None),
        }
    }
}
