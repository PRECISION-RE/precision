use std::{
    alloc::Layout,
    marker::PhantomData,
    num::{NonZeroU16, NonZeroUsize},
    sync::atomic::AtomicUsize,
};

use super::{StoredFirstText, StoredInspectionFields, StoredScalar};
use crate::codec::SourceEvent;
use crate::codec::source::ScannedSourceSpan;
use precision_wire_model::SourcePosition;

pub(super) type CompactScalarMember = (usize, &'static [&'static str], &'static [StoredScalar]);

#[expect(
    clippy::cast_possible_truncation,
    reason = "a digit count of a 64-bit integer fits a byte"
)]
const SHORT_UNSIGNED_BYTES: u8 = precision_decimal_integer::MAX_SAFE_JSON_INTEGER.ilog10() as u8;
#[expect(
    clippy::cast_possible_truncation,
    reason = "a quoted digest is 66 bytes"
)]
const SHA256_LITERAL_BYTES: u8 = (precision_binary_model::SHA256_HEX_CHARS + 2) as u8;
const NULL_LITERAL_MARKER: u8 = u8::MAX;
const _: () = assert!(
    SHORT_UNSIGNED_BYTES < SHA256_LITERAL_BYTES && SHA256_LITERAL_BYTES < NULL_LITERAL_MARKER
);

pub(super) enum ProvedLiteral {
    Unsigned,
    Null,
    Sha256 { nullable: bool },
}

/// Selected token offsets in one immutable byte slice. A slot fits in one machine word.
#[derive(Clone, Copy, Debug)]
#[repr(transparent)]
pub(in crate::codec) struct StoredPositions<const N: usize>([Option<NonZeroUsize>; N]);

pub(super) trait PositionSlots<const N: usize>: std::fmt::Debug {
    fn get(&self, slot: usize) -> Option<SourcePosition>;
    fn proves_requested_order(&self, _names: &[&str; N]) -> bool {
        false
    }
    fn proved_literal(&self, _slot: usize, _kind: ProvedLiteral) -> Option<(NonZeroU16, u8)> {
        None
    }
    fn proved_scalar_object(
        &self,
        _slot: usize,
        _names: &[&str],
        _scalars: &[StoredScalar],
    ) -> Option<(NonZeroU16, u8)> {
        None
    }
    fn proved_declared_scalar(&self, _slot: usize) -> Option<(NonZeroU16, u8)> {
        None
    }
    fn proved_declared_member_end(&self, _start: usize, _names: &[&str]) -> Option<u16> {
        None
    }
    fn proved_declared_first_literal(&self, _start: usize, _names: &[&str]) -> Option<(u16, u16)> {
        None
    }
    fn take_proved_terminal_fields(
        &self,
        _start: usize,
        _names: &[&str],
    ) -> Option<ObservedTerminalFields<N>> {
        None
    }
}

/// Carries a proved terminal object beside the original root positions.
/// The inspection moves its proof into the selected result at most once.
pub(super) struct InspectedTerminalPositions<P, const N: usize> {
    pub(super) positions: P,
    pub(super) terminal: std::cell::Cell<Option<ObservedTerminalFields<N>>>,
}

impl<P: std::fmt::Debug, const N: usize> std::fmt::Debug for InspectedTerminalPositions<P, N> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InspectedTerminalPositions")
            .field("positions", &self.positions)
            .finish_non_exhaustive()
    }
}

impl<P: PositionSlots<N>, const N: usize> PositionSlots<N> for InspectedTerminalPositions<P, N> {
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        self.positions.get(slot)
    }

    fn proves_requested_order(&self, names: &[&str; N]) -> bool {
        self.positions.proves_requested_order(names)
    }

    fn proved_literal(&self, slot: usize, kind: ProvedLiteral) -> Option<(NonZeroU16, u8)> {
        self.positions.proved_literal(slot, kind)
    }

    fn proved_scalar_object(
        &self,
        slot: usize,
        names: &[&str],
        scalars: &[StoredScalar],
    ) -> Option<(NonZeroU16, u8)> {
        self.positions.proved_scalar_object(slot, names, scalars)
    }

    fn proved_declared_member_end(&self, start: usize, names: &[&str]) -> Option<u16> {
        self.positions.proved_declared_member_end(start, names)
    }

    fn proved_declared_first_literal(&self, start: usize, names: &[&str]) -> Option<(u16, u16)> {
        self.positions.proved_declared_first_literal(start, names)
    }

    fn take_proved_terminal_fields(
        &self,
        start: usize,
        names: &[&str],
    ) -> Option<ObservedTerminalFields<N>> {
        self.positions.proved_declared_member_end(start, names)?;
        self.terminal.take()
    }
}

// Store distances from the end of the proved terminal object.  Its first
// field has already been checked by the original prefix proof.
#[derive(Debug)]
pub(super) struct ObservedTerminalFields<const N: usize> {
    from_end: [u16; N],
}

impl<const N: usize> ObservedTerminalFields<N> {
    pub(super) const fn empty() -> Self {
        Self { from_end: [0; N] }
    }

    pub(super) fn observe(&mut self, index: usize, remaining: &[u8]) -> Option<()> {
        self.observe_distance(index, u16::try_from(remaining.len()).ok()?)
    }

    pub(super) fn observe_distance(&mut self, index: usize, distance: u16) -> Option<()> {
        *self.from_end.get_mut(index)? = distance;
        Some(())
    }

    pub(super) fn range(
        &self,
        object_start: usize,
        object_end: usize,
        declared: &[&str],
        index: usize,
    ) -> Option<std::ops::Range<usize>> {
        let (start, end) = self.distances(declared, index)?;
        let start = object_end.checked_sub(usize::from(start))?;
        let end = object_end.checked_sub(usize::from(end))?;
        (object_start < start).then_some(start..end)
    }

    pub(super) fn distances(&self, declared: &[&str], index: usize) -> Option<(u16, u16)> {
        if declared.len().checked_sub(1)? != N {
            return None;
        }
        let start = *self.from_end.get(index.checked_sub(1)?)?;
        let end = match self.from_end.get(index) {
            Some(next) => next
                .checked_add(u16::try_from(declared.get(index + 1)?.len().checked_add(4)?).ok()?)?,
            None => 1,
        };
        (start > end && end > 0).then_some((start, end))
    }
}

/// Presents verified offsets in the inspection's requested field order.
pub(super) struct RequestedPositions<'names, Positions, Layout, const N: usize> {
    pub(super) positions: Positions,
    pub(super) requested: &'names [&'names str; N],
    pub(super) declaration: PhantomData<fn() -> Layout>,
}

impl<Positions: std::fmt::Debug, Layout, const N: usize> std::fmt::Debug
    for RequestedPositions<'_, Positions, Layout, N>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RequestedPositions")
            .field("positions", &self.positions)
            .field("requested", &self.requested)
            .finish()
    }
}

impl<Positions, Layout: CompactLayout, const N: usize>
    RequestedPositions<'_, Positions, Layout, N>
{
    fn original_slot(&self, slot: usize) -> Option<usize> {
        let name = self.requested.get(slot)?;
        Layout::ROOT_MEMBERS
            .iter()
            .position(|declared| declared == name)
    }
}

impl<Positions: PositionSlots<N>, Layout: CompactLayout, const N: usize> PositionSlots<N>
    for RequestedPositions<'_, Positions, Layout, N>
{
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        self.positions.get(self.original_slot(slot)?)
    }
    fn proved_scalar_object(
        &self,
        slot: usize,
        names: &[&str],
        scalars: &[StoredScalar],
    ) -> Option<(NonZeroU16, u8)> {
        self.positions
            .proved_scalar_object(self.original_slot(slot)?, names, scalars)
    }
    fn proved_declared_member_end(&self, start: usize, names: &[&str]) -> Option<u16> {
        self.positions.proved_declared_member_end(start, names)
    }
    fn proved_declared_first_literal(&self, start: usize, names: &[&str]) -> Option<(u16, u16)> {
        self.positions.proved_declared_first_literal(start, names)
    }
    fn take_proved_terminal_fields(
        &self,
        start: usize,
        names: &[&str],
    ) -> Option<ObservedTerminalFields<N>> {
        self.positions.take_proved_terminal_fields(start, names)
    }
}

/// Positions needed by an inspector after it has consumed the complete record proof.
pub(super) struct SelectedObservedPositions<Layout, const N: usize> {
    positions: CompactStoredPositions<4>,
    terminal_end: u16,
    declarations: PhantomData<fn() -> Layout>,
}

impl<Layout, const N: usize> std::fmt::Debug for SelectedObservedPositions<Layout, N> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SelectedObservedPositions")
            .field("positions", &self.positions)
            .field("terminal_end", &self.terminal_end)
            .finish()
    }
}

impl<Layout, const N: usize> SelectedObservedPositions<Layout, N>
where
    Layout: CompactLayout,
{
    pub(super) fn proof_workspace<P: FieldwisePositions<N>>() -> usize {
        let terminal = size_of::<(&P, usize, Option<SourcePosition>, Option<u16>)>();
        let copying = size_of::<(&P, Option<CompactStoredPositions<4>>, u16)>();
        size_of::<Option<Self>>() + terminal.max(copying)
    }

    pub(super) fn from_proved<P: FieldwisePositions<N>>(
        original: &P,
        available: u64,
    ) -> Option<Self> {
        if Self::proof_workspace::<P>() as u64 > available {
            return None;
        }
        let start = N.checked_sub(4)?;
        let (terminal, names) = Layout::DECLARED_MEMBER?;
        if !(start..N).contains(&terminal) {
            return None;
        }
        let terminal_end =
            original.proved_declared_member_end(original.get(terminal)?.value(), names)?;
        let positions = original.compact_suffix::<4>()?;
        if !matches!(positions.0, [Some(_), Some(_), Some(_), Some(_)]) {
            return None;
        }
        Some(Self {
            positions,
            terminal_end,
            declarations: PhantomData,
        })
    }
}

impl<Layout, const N: usize> PositionSlots<N> for SelectedObservedPositions<Layout, N>
where
    Layout: CompactLayout,
{
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        self.positions.get(slot.checked_sub(N.checked_sub(4)?)?)
    }

    fn proved_declared_member_end(&self, start: usize, names: &[&str]) -> Option<u16> {
        let (slot, declared) = Layout::DECLARED_MEMBER?;
        (self.get(slot)?.value() == start && names == declared).then_some(self.terminal_end)
    }
}

pub(super) type TerminalReplayOffsets<const N: usize> = (CompactStoredPositions<N>, u16);

/// Root positions selected after the complete record proof, for typed replay.
pub(super) struct SelectedReplayPositions<
    Layout,
    Fields,
    const N: usize,
    const REQUESTED: bool = false,
> {
    positions: CompactStoredPositions<5>,
    terminal_end: u16,
    declarations: PhantomData<fn() -> (Layout, Fields)>,
}

impl<Layout, Fields, const N: usize, const REQUESTED: bool> std::fmt::Debug
    for SelectedReplayPositions<Layout, Fields, N, REQUESTED>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SelectedReplayPositions")
            .field("positions", &self.positions)
            .field("terminal_end", &self.terminal_end)
            .finish()
    }
}

impl<Layout, Fields: StoredInspectionFields, const N: usize, const REQUESTED: bool>
    SelectedReplayPositions<Layout, Fields, N, REQUESTED>
{
    pub(super) const MAX_FIELDS: usize = 5;

    pub(super) fn handoff_workspace<P: FieldwisePositions<N>>() -> usize {
        let moving =
            size_of::<Result<TerminalReplayOffsets<N>, P>>().saturating_sub(size_of::<P>());
        let choosing = size_of::<(TerminalReplayOffsets<N>, Self, usize, Option<usize>)>();
        moving.max(choosing.saturating_sub(size_of::<P>()))
    }

    pub(super) fn from_offsets((original, terminal_end): TerminalReplayOffsets<N>) -> Self {
        let positions = CompactStoredPositions(std::array::from_fn(|index| {
            let slot = *Fields::COMPACT_REPLAY_MEMBERS.get(index)?;
            original.0.get(slot).copied().flatten()
        }));
        Self {
            positions,
            terminal_end,
            declarations: PhantomData,
        }
    }

    fn root_position(&self, slot: usize) -> Option<SourcePosition> {
        let selected = Fields::COMPACT_REPLAY_MEMBERS
            .iter()
            .position(|&member| member == slot)?;
        self.positions.get(selected)
    }
}

impl<Layout, Fields, const N: usize, const REQUESTED: bool> PositionSlots<N>
    for SelectedReplayPositions<Layout, Fields, N, REQUESTED>
where
    Layout: CompactLayout,
    Fields: StoredInspectionFields,
{
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        let root_slot = if REQUESTED {
            let name = Fields::COMPACT_REPLAY_NAMES.get(slot)?;
            Layout::ROOT_MEMBERS
                .iter()
                .position(|member| member == name)?
        } else {
            slot
        };
        self.root_position(root_slot)
    }

    fn proves_requested_order(&self, names: &[&str; N]) -> bool {
        REQUESTED && names.as_slice() == Fields::COMPACT_REPLAY_NAMES
    }

    fn proved_declared_member_end(&self, start: usize, names: &[&str]) -> Option<u16> {
        let (slot, declared) = Layout::DECLARED_MEMBER?;
        (self.root_position(slot)?.value() == start && names == declared)
            .then_some(self.terminal_end)
    }
}

/// The exact root positions of a document whose whole extent fits in u16.
#[derive(Clone, Copy, Debug)]
pub(super) struct CompactStoredPositions<const N: usize>([Option<NonZeroU16>; N]);

impl<const N: usize> CompactStoredPositions<N> {
    pub(super) const fn supports_extent(extent: usize) -> bool {
        extent <= u16::MAX as usize
    }

    pub(super) fn get(&self, slot: usize) -> Option<SourcePosition> {
        self.0
            .get(slot)
            .copied()
            .flatten()
            .map(|offset| SourcePosition::new(usize::from(offset.get()) - 1))
    }

    pub(super) fn from_slots(mut position: impl FnMut(usize) -> Option<SourcePosition>) -> Self {
        let mut positions = Self::empty();
        for slot in 0..N {
            positions.set(slot, position(slot));
        }
        positions
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a slot names one of the declared members"
    )]
    #[expect(
        clippy::expect_used,
        reason = "the checked source extent proves each position fits"
    )]
    pub(super) fn set(&mut self, slot: usize, position: Option<SourcePosition>) {
        self.0[slot] = position.map(|position| {
            let offset = u16::try_from(position.value() + 1)
                .expect("a token position fits its original document extent");
            NonZeroU16::new(offset).expect("a source position is encoded one-based")
        });
    }
}

/// Owns one declared root layout. A wide document never duplicates the
/// address table in the compact inline representation.
pub(super) enum DeclaredPositions<const N: usize> {
    Compact(CompactStoredPositions<N>),
    Wide(triomphe::UniqueArc<StoredPositions<N>>),
}

impl<const N: usize> std::fmt::Debug for DeclaredPositions<N> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compact(positions) => formatter.debug_tuple("Compact").field(positions).finish(),
            Self::Wide(positions) => formatter.debug_tuple("Wide").field(&**positions).finish(),
        }
    }
}

impl<const N: usize> DeclaredPositions<N> {
    pub(super) fn backing_bytes(&self) -> Option<usize> {
        match self {
            Self::Compact(_) => Some(0),
            Self::Wide(_) => StoredPositions::<N>::backing_bytes(),
        }
    }
}

impl<const N: usize> PositionSlots<N> for DeclaredPositions<N> {
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        match self {
            Self::Compact(positions) => positions.get(slot),
            Self::Wide(positions) => positions.get(slot),
        }
    }
}

/// The active offset array stays inline through the complete stored proof.
/// Only a validated wide result needs separate backing for its later owner.
pub(super) trait FieldwisePositions<const N: usize>: PositionSlots<N> + Sized {
    type Scan: ScannedSourceSpan;
    const OBSERVES_LITERALS: bool = false;
    const OBSERVED_POSITION_ARGUMENT_BYTES: usize = size_of::<Option<SourcePosition>>();
    const SCALAR_OBJECTS: &'static [CompactScalarMember] = &[];
    fn empty() -> Self;
    fn compact_suffix<const M: usize>(&self) -> Option<CompactStoredPositions<M>> {
        None
    }
    fn into_terminal_replay_offsets(self) -> Result<TerminalReplayOffsets<N>, Self> {
        Err(self)
    }
    fn set(&mut self, slot: usize, position: Option<SourcePosition>);
    fn set_observed_position(&mut self, slot: u16, offset: u16) -> Option<()> {
        self.set(
            usize::from(slot),
            Some(SourcePosition::new(usize::from(offset))),
        );
        Some(())
    }
    fn record_literal(&mut self, _slot: usize, _token: &[u8]) {}
    fn record_scalar_object(&mut self, _slot: usize, _length: u8) {}
    fn scalar_objects_verified(&mut self, _verified: bool) {}
    fn begin_grammar_literals(&mut self, _available: usize) {}
    fn has_grammar_literals(&self) -> bool {
        false
    }
    fn observe_grammar_literal(
        &mut self,
        _source: &[u8],
        _slot: u16,
        _event: &SourceEvent<'_>,
        _top_value: bool,
    ) {
    }
    fn observe_declared_member(&mut self, _source: &[u8], _slot: u16, _event: &SourceEvent<'_>) {}
    fn prove_declared_first_literal(&mut self, _source: &[u8], _available: usize) {}
    fn discard_declared_member_proof(&mut self) {}
    fn backing_bytes() -> Option<usize>;
    fn into_declared(self) -> Result<DeclaredPositions<N>, triomphe::AllocError>;
}

impl<const N: usize> FieldwisePositions<N> for CompactStoredPositions<N> {
    type Scan = (u16, u16);
    const OBSERVED_POSITION_ARGUMENT_BYTES: usize = size_of::<(u16, Option<NonZeroU16>)>();

    fn empty() -> Self {
        Self([None; N])
    }

    fn set(&mut self, slot: usize, position: Option<SourcePosition>) {
        Self::set(self, slot, position);
    }

    fn set_observed_position(&mut self, slot: u16, offset: u16) -> Option<()> {
        let encoded = NonZeroU16::new(offset.checked_add(1)?)?;
        *self.0.get_mut(usize::from(slot))? = Some(encoded);
        Some(())
    }

    fn backing_bytes() -> Option<usize> {
        Some(0)
    }

    fn into_declared(self) -> Result<DeclaredPositions<N>, triomphe::AllocError> {
        Ok(DeclaredPositions::Compact(self))
    }
}

pub(super) trait CompactLayout {
    const SCALAR_OBJECTS: &'static [CompactScalarMember];
    const ROOT_MEMBERS: &'static [&'static str] = &[];
    const DECLARED_MEMBER: Option<(usize, &'static [&'static str])> = None;
    const FIRST_LITERAL: Option<StoredFirstText> = None;
}

impl CompactLayout for () {
    const SCALAR_OBJECTS: &'static [CompactScalarMember] = &[];
}

pub(super) struct ModelCompactLayout<Root, const N: usize>(PhantomData<fn() -> Root>);

impl<Root: super::StoredObjectModel<N>, const N: usize> CompactLayout
    for ModelCompactLayout<Root, N>
{
    const SCALAR_OBJECTS: &'static [CompactScalarMember] = Root::COMPACT_SCALAR_MEMBERS;
    const ROOT_MEMBERS: &'static [&'static str] = &Root::MEMBERS;
    const DECLARED_MEMBER: Option<(usize, &'static [&'static str])> = Root::COMPACT_DECLARED_MEMBER;
    const FIRST_LITERAL: Option<StoredFirstText> = Root::COMPACT_DECLARED_FIRST_LITERAL;
}

#[derive(Debug, Clone, Copy)]
enum DeclaredMemberObservation {
    Unseen,
    Names(u16),
    Complete(u16),
    Rejected,
}

#[derive(Clone, Copy, Debug)]
enum FirstDeclaredLiteral {
    Unseen,
    Scalar { end: u16, step: u8 },
    Span { start: u16, end: u16 },
    Proved { start: u16, end: u16 },
}

/// The original compact positions and proved canonical literals from one declaration.
pub(super) struct ObservedStoredPositions<const N: usize, Layout = ()> {
    positions: CompactStoredPositions<N>,
    literals: [u8; N],
    scalar_objects_verified: bool,
    grammar_literals: bool,
    declared_member: DeclaredMemberObservation,
    first_literal: FirstDeclaredLiteral,
    layout: PhantomData<fn() -> Layout>,
}

impl<const N: usize, Layout> ObservedStoredPositions<N, Layout> {
    pub(super) const fn first_literal_proof_workspace() -> usize {
        // Keep the destination and coordinates until the predicate succeeds.
        StoredFirstText::workspace_bytes() + size_of::<&mut Self>() + size_of::<(u16, u16)>()
    }
}

impl<const N: usize, Layout> std::fmt::Debug for ObservedStoredPositions<N, Layout> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ObservedStoredPositions")
            .field("positions", &self.positions)
            .field("literals", &self.literals)
            .field("declared_member", &self.declared_member)
            .finish_non_exhaustive()
    }
}

impl<const N: usize, Layout: CompactLayout> PositionSlots<N>
    for ObservedStoredPositions<N, Layout>
{
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        self.positions.get(slot)
    }

    fn proved_literal(&self, slot: usize, kind: ProvedLiteral) -> Option<(NonZeroU16, u8)> {
        let length = match (kind, *self.literals.get(slot)?) {
            (ProvedLiteral::Unsigned, length @ 1..=SHORT_UNSIGNED_BYTES) => length,
            (ProvedLiteral::Sha256 { .. }, SHA256_LITERAL_BYTES) => SHA256_LITERAL_BYTES,
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the null literal is four bytes"
            )]
            (
                ProvedLiteral::Null | ProvedLiteral::Sha256 { nullable: true },
                NULL_LITERAL_MARKER,
            ) => b"null".len() as u8,
            _ => return None,
        };
        Some((self.positions.0.get(slot).copied().flatten()?, length))
    }

    fn proved_scalar_object(
        &self,
        slot: usize,
        names: &[&str],
        scalars: &[StoredScalar],
    ) -> Option<(NonZeroU16, u8)> {
        if !self.scalar_objects_verified {
            return None;
        }
        let (_, declared_names, declared_scalars) = Layout::SCALAR_OBJECTS
            .iter()
            .find(|(declared_slot, _, _)| slot == *declared_slot)?;
        if names != *declared_names || scalars != *declared_scalars {
            return None;
        }
        self.proved_declared_scalar(slot)
    }

    fn proved_declared_scalar(&self, slot: usize) -> Option<(NonZeroU16, u8)> {
        if !self.scalar_objects_verified {
            return None;
        }
        let length = *self.literals.get(slot)?;
        if length <= SHA256_LITERAL_BYTES || length == NULL_LITERAL_MARKER {
            return None;
        }
        Some((self.positions.0.get(slot).copied().flatten()?, length))
    }

    fn proved_declared_member_end(&self, start: usize, names: &[&str]) -> Option<u16> {
        let (slot, declared_names) = Layout::DECLARED_MEMBER?;
        if self.get(slot)?.value() == start
            && names == declared_names
            && let DeclaredMemberObservation::Complete(end) = self.declared_member
        {
            Some(end)
        } else {
            None
        }
    }

    fn proved_declared_first_literal(&self, start: usize, names: &[&str]) -> Option<(u16, u16)> {
        self.proved_declared_member_end(start, names)?;
        let FirstDeclaredLiteral::Proved { start, end } = self.first_literal else {
            return None;
        };
        Some((start, end))
    }
}

impl<const N: usize, Layout: CompactLayout> FieldwisePositions<N>
    for ObservedStoredPositions<N, Layout>
{
    type Scan = (u16, u16);
    const OBSERVES_LITERALS: bool = true;
    const SCALAR_OBJECTS: &'static [CompactScalarMember] = Layout::SCALAR_OBJECTS;

    fn compact_suffix<const M: usize>(&self) -> Option<CompactStoredPositions<M>> {
        Some(CompactStoredPositions(*self.positions.0.last_chunk::<M>()?))
    }

    fn into_terminal_replay_offsets(self) -> Result<TerminalReplayOffsets<N>, Self> {
        let DeclaredMemberObservation::Complete(end) = self.declared_member else {
            return Err(self);
        };
        Ok((self.positions, end))
    }

    fn empty() -> Self {
        Self {
            positions: CompactStoredPositions::empty(),
            literals: [0; N],
            scalar_objects_verified: false,
            grammar_literals: false,
            declared_member: DeclaredMemberObservation::Unseen,
            first_literal: FirstDeclaredLiteral::Unseen,
            layout: PhantomData,
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a slot names one of the declared members"
    )]
    fn set(&mut self, slot: usize, position: Option<SourcePosition>) {
        self.literals[slot] = 0;
        self.positions.set(slot, position);
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a slot names one of the declared members"
    )]
    fn record_literal(&mut self, slot: usize, token: &[u8]) {
        let Ok(length) = u8::try_from(token.len()) else {
            self.literals[slot] = 0;
            return;
        };
        // A short digit sequence cannot exceed the exact integer range.
        self.literals[slot] = if matches!(length, 1..=SHORT_UNSIGNED_BYTES)
            && token.iter().all(u8::is_ascii_digit)
            && (length == 1 || token.first() != Some(&b'0'))
        {
            length
        } else if length == SHA256_LITERAL_BYTES
            && token
                .first_chunk()
                .is_some_and(super::member_literal::is_sha256_literal)
        {
            SHA256_LITERAL_BYTES
        } else if token == b"null" {
            NULL_LITERAL_MARKER
        } else {
            0
        };
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a slot names one of the declared members"
    )]
    fn record_scalar_object(&mut self, slot: usize, length: u8) {
        // The scalar receipts already use 1–15, 66 and 255.
        if length > SHA256_LITERAL_BYTES && length != NULL_LITERAL_MARKER {
            self.literals[slot] = length;
        }
    }

    fn scalar_objects_verified(&mut self, verified: bool) {
        self.scalar_objects_verified = verified;
    }

    fn begin_grammar_literals(&mut self, available: usize) {
        let selecting = size_of::<core::slice::Iter<'_, CompactScalarMember>>()
            + size_of::<Option<&CompactScalarMember>>();
        let validating = size_of::<&CompactScalarMember>()
            + size_of::<(&[u8], &str)>()
            + size_of::<(u16, u8, bool)>();
        // A numeric token's digit scan finishes before its fixed ceiling
        // is borrowed. Both phases fit the token and one other view.
        let literal = size_of::<&[u8]>() + size_of::<core::slice::Iter<'_, u8>>();
        let schemas = Layout::SCALAR_OBJECTS;
        // The scalar cursor uses the first-literal slot before the terminal
        // member reaches it. Keep independent and ambiguous declarations on replay.
        self.grammar_literals = available >= selecting.max(validating).max(literal)
            && schemas
                .iter()
                .enumerate()
                .all(|(index, (slot, names, kinds))| {
                    names.len() == kinds.len()
                        && !schemas
                            .iter()
                            .take(index)
                            .any(|(earlier, _, _)| earlier == slot)
                        && Layout::DECLARED_MEMBER.is_none_or(|(terminal, _)| *slot < terminal)
                });
    }

    fn has_grammar_literals(&self) -> bool {
        self.grammar_literals
    }

    #[expect(
        clippy::expect_used,
        reason = "the grammar proved the scalar, its layout and its span before this call"
    )]
    #[expect(
        clippy::indexing_slicing,
        reason = "the grammar spans lie within the source and its slots within the declared members"
    )]
    fn observe_grammar_literal(
        &mut self,
        source: &[u8],
        slot: u16,
        event: &SourceEvent<'_>,
        top_value: bool,
    ) {
        use justjson::parser::Token;

        if !self.grammar_literals {
            return;
        }
        if top_value {
            let slot = usize::from(slot);
            self.record_literal(slot, &source[event.span.clone()]);
            if matches!(event.token, Token::Object)
                && Layout::SCALAR_OBJECTS
                    .iter()
                    .any(|(member, _, _)| *member == slot)
            {
                let end =
                    u16::try_from(event.span.end).expect("the compact grammar owns this span");
                self.first_literal = FirstDeclaredLiteral::Scalar { end, step: 0 };
            }
            return;
        }
        let FirstDeclaredLiteral::Scalar { end, step } = self.first_literal else {
            return;
        };
        let slot = usize::from(
            slot.checked_sub(1)
                .expect("the active scalar has its outer slot"),
        );
        let schema = Layout::SCALAR_OBJECTS
            .iter()
            .find(|(member, _, _)| *member == slot)
            .expect("the active scalar was selected from the same layout");
        self.first_literal = FirstDeclaredLiteral::Unseen;
        if event.span.start != usize::from(end) {
            return;
        }
        let end = u16::try_from(event.span.end).expect("the compact grammar owns this span");
        let token = &source[event.span.clone()];
        match super::value::canonical_scalar_object_step(schema, step, token) {
            Some(false) if event.depth == 2 => {
                if let Some(step) = step.checked_add(1) {
                    self.first_literal = FirstDeclaredLiteral::Scalar { end, step };
                }
            }
            Some(true) if event.depth == 1 => {
                let start = self.positions.0[slot]
                    .expect("the grammar proved the scalar's start")
                    .get()
                    - 1;
                if let Ok(length) = u8::try_from(end - start) {
                    self.record_scalar_object(slot, length);
                }
            }
            _ => {}
        }
    }

    fn observe_declared_member(&mut self, source: &[u8], outer_slot: u16, event: &SourceEvent<'_>) {
        use justjson::parser::Token;

        let Some((slot, names)) = Layout::DECLARED_MEMBER else {
            return;
        };
        self.declared_member = match (self.declared_member, event.depth, &event.token) {
            (DeclaredMemberObservation::Unseen, 1, Token::Object)
                if usize::from(outer_slot) == slot =>
            {
                DeclaredMemberObservation::Names(0)
            }
            (DeclaredMemberObservation::Names(next), 2, Token::String(_)) if event.member_name => {
                let literal = source
                    .get(event.span.clone())
                    .and_then(|token| token.strip_prefix(b"\"")?.strip_suffix(b"\""));
                match (names.get(usize::from(next)), next.checked_add(1)) {
                    (Some(name), Some(next)) if literal == Some(name.as_bytes()) => {
                        DeclaredMemberObservation::Names(next)
                    }
                    _ => DeclaredMemberObservation::Rejected,
                }
            }
            (DeclaredMemberObservation::Names(1), 2, Token::String(_))
                if Layout::FIRST_LITERAL.is_some() && !event.member_name =>
            {
                if let (Ok(start), Ok(end)) = (
                    u16::try_from(event.span.start),
                    u16::try_from(event.span.end),
                ) {
                    self.first_literal = FirstDeclaredLiteral::Span { start, end };
                }
                DeclaredMemberObservation::Names(1)
            }
            (DeclaredMemberObservation::Names(next), 1, Token::ObjectEnd) => {
                match u16::try_from(event.span.end) {
                    Ok(end) if usize::from(next) == names.len() => {
                        DeclaredMemberObservation::Complete(end)
                    }
                    _ => DeclaredMemberObservation::Rejected,
                }
            }
            (previous, _, _) => previous,
        };
    }

    fn discard_declared_member_proof(&mut self) {
        self.declared_member = DeclaredMemberObservation::Unseen;
        self.first_literal = FirstDeclaredLiteral::Unseen;
    }

    fn prove_declared_first_literal(&mut self, source: &[u8], available: usize) {
        let Some(literal) = Layout::FIRST_LITERAL else {
            return;
        };
        let FirstDeclaredLiteral::Span { start, end } = self.first_literal else {
            return;
        };
        if !matches!(self.declared_member, DeclaredMemberObservation::Complete(_)) {
            return;
        }
        if Self::first_literal_proof_workspace() > available {
            return;
        }
        if source
            .get(usize::from(start)..usize::from(end))
            .is_some_and(|token| literal.accepts(token))
        {
            self.first_literal = FirstDeclaredLiteral::Proved { start, end };
        }
    }

    fn backing_bytes() -> Option<usize> {
        Some(0)
    }

    fn into_declared(self) -> Result<DeclaredPositions<N>, triomphe::AllocError> {
        self.positions.into_declared()
    }
}

impl<const N: usize> FieldwisePositions<N> for StoredPositions<N> {
    type Scan = std::ops::Range<usize>;

    fn empty() -> Self {
        StoredPositions::empty()
    }

    fn set(&mut self, slot: usize, position: Option<SourcePosition>) {
        Self::set(self, slot, position);
    }

    fn backing_bytes() -> Option<usize> {
        // UniqueArc owns the same fixed counter and value layout as Arc.
        let (layout, _) = Layout::new::<AtomicUsize>()
            .extend(Layout::new::<Self>())
            .ok()?;
        Some(layout.pad_to_align().size())
    }

    fn into_declared(self) -> Result<DeclaredPositions<N>, triomphe::AllocError> {
        triomphe::UniqueArc::try_new(self).map(DeclaredPositions::Wide)
    }
}

impl<const N: usize> StoredPositions<N> {
    pub(super) const fn empty() -> Self {
        Self([None; N])
    }

    pub(in crate::codec) fn from_slots(
        mut position: impl FnMut(usize) -> Option<SourcePosition>,
    ) -> Self {
        Self(std::array::from_fn(|slot| Self::encode(position(slot))))
    }

    pub(in crate::codec) fn get(&self, slot: usize) -> Option<SourcePosition> {
        Self::decode(self.0.get(slot).copied().flatten())
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a slot names one of the declared members"
    )]
    pub(super) fn set(&mut self, slot: usize, position: Option<SourcePosition>) {
        self.0[slot] = Self::encode(position);
    }

    #[cfg(test)]
    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = Option<SourcePosition>> + '_ {
        self.0.iter().copied().map(Self::decode)
    }

    #[expect(
        clippy::expect_used,
        reason = "a token offset in a slice cannot be usize::MAX"
    )]
    fn encode(position: Option<SourcePosition>) -> Option<NonZeroUsize> {
        position.map(|position| {
            // A byte offset into a slice cannot be usize::MAX.
            NonZeroUsize::new(!position.value()).expect("a stored token is inside its source slice")
        })
    }

    fn decode(position: Option<NonZeroUsize>) -> Option<SourcePosition> {
        position.map(|position| SourcePosition::new(!position.get()))
    }
}

impl<const N: usize> PositionSlots<N> for StoredPositions<N> {
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        Self::get(self, slot)
    }
}

impl<const N: usize> PositionSlots<N> for CompactStoredPositions<N> {
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        Self::get(self, slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_positions_preserve_original_offsets_across_the_compact_boundary() {
        fn populate<P: FieldwisePositions<3>>(extent: usize) -> DeclaredPositions<3> {
            let mut positions = P::empty();
            positions.set(0, Some(SourcePosition::new(0)));
            positions.set(2, Some(SourcePosition::new(extent - 1)));
            positions.set(1, Some(SourcePosition::new(0)));
            positions.set(1, None);
            positions.into_declared().unwrap()
        }

        let compact_limit = usize::from(u16::MAX);
        assert!(CompactStoredPositions::<3>::supports_extent(compact_limit));
        assert!(!CompactStoredPositions::<3>::supports_extent(
            compact_limit + 1
        ));
        for (extent, is_compact) in [(compact_limit, true), (compact_limit + 1, false)] {
            let positions = if is_compact {
                populate::<CompactStoredPositions<3>>(extent)
            } else {
                populate::<StoredPositions<3>>(extent)
            };
            assert_eq!(
                matches!(positions, DeclaredPositions::Compact(_)),
                is_compact
            );
            assert_eq!(positions.backing_bytes() == Some(0), is_compact);
            assert_eq!(positions.get(0), Some(SourcePosition::new(0)));
            assert_eq!(positions.get(1), None);
            assert_eq!(positions.get(2), Some(SourcePosition::new(extent - 1)));
        }
    }

    #[test]
    fn optional_offsets_keep_one_word_per_slot() {
        assert_eq!(size_of::<StoredPositions<3>>(), size_of::<[usize; 3]>());
        let mut positions = StoredPositions::<3>::empty();
        positions.set(0, Some(SourcePosition::new(0)));
        positions.set(2, Some(SourcePosition::new(isize::MAX as usize - 1)));
        assert_eq!(positions.get(0), Some(SourcePosition::new(0)));
        assert_eq!(positions.get(1), None);
        assert_eq!(
            positions.get(2),
            Some(SourcePosition::new(isize::MAX as usize - 1))
        );
        assert_eq!(positions.get(3), None);
        positions.set(0, None);
        assert_eq!(positions.get(0), None);
    }
}
