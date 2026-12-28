use std::{cmp::Ordering, ops::ControlFlow};

use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_resource_bounds::{ResourceAdmission, ResourceBound, ResourceBoundError};

use crate::derived::accounting::add;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::{
    AccountedRows, NamespaceUnverified, RowKind, UnverifiedFigure, UnverifiedOperation,
};
use crate::{DerivedError, JournalError};

/// Writes raw counts to their owner and stages scoped refusals until inspection completes.
pub(super) struct NamespaceCensus<
    'census,
    'scope,
    'namespace,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(super) rows: Option<&'census mut AccountedRows>,
    pub(super) outcomes:
        &'census mut NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>,
}

impl<A> NamespaceCensus<'_, '_, '_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) fn count_item(&mut self, kind: RowKind) -> Result<(), JournalError> {
        if let Some(rows) = &mut self.rows {
            rows.items = add(rows.items, 1)?;
            if kind == RowKind::Claim {
                rows.claims = add(rows.claims, 1)?;
            }
        }
        Ok(())
    }

    pub(super) fn retain(
        &mut self,
        outcome: NamespaceUnverified,
    ) -> Result<ControlFlow<()>, JournalError> {
        self.outcomes.add(outcome)
    }

    pub(super) fn retain_granted(
        &mut self,
        scope: ScopedOutcome,
        grant: MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<()>, JournalError> {
        self.outcomes.add_granted_scope(scope, grant)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(in crate::derived::storage) struct ScopedOutcome {
    kind: ScopeKind,
    amounts: ScopeAmounts,
}

/// The operation and figure label accompany the same retained pair of amounts.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum ScopeKind {
    HeaderExact,
    HeaderLowerBound,
    AttestationExact,
    AttestationLowerBound,
    RowExact,
    RowLowerBound,
}

impl ScopeKind {
    const fn new(operation: UnverifiedOperation, lower_bound: bool) -> Self {
        match (operation, lower_bound) {
            (UnverifiedOperation::HeaderValidation, false) => Self::HeaderExact,
            (UnverifiedOperation::HeaderValidation, true) => Self::HeaderLowerBound,
            (UnverifiedOperation::AttestationRow, false) => Self::AttestationExact,
            (UnverifiedOperation::AttestationRow, true) => Self::AttestationLowerBound,
            (UnverifiedOperation::RowValidation, false) => Self::RowExact,
            (UnverifiedOperation::RowValidation, true) => Self::RowLowerBound,
        }
    }

    const fn operation(self) -> UnverifiedOperation {
        match self {
            Self::HeaderExact | Self::HeaderLowerBound => UnverifiedOperation::HeaderValidation,
            Self::AttestationExact | Self::AttestationLowerBound => {
                UnverifiedOperation::AttestationRow
            }
            Self::RowExact | Self::RowLowerBound => UnverifiedOperation::RowValidation,
        }
    }

    const fn is_lower_bound(self) -> bool {
        matches!(
            self,
            Self::HeaderLowerBound | Self::AttestationLowerBound | Self::RowLowerBound
        )
    }
}

type CompactAmounts = [[u8; size_of::<u16>()]; 2];
type WideAmounts = [[u8; size_of::<u64>()]; 2];
#[derive(Clone, Copy)]
enum OutcomeAmount {
    Limit,
    Figure,
}

/// A scope whose two measured amounts fit the compact opening dictionary.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(in crate::derived::storage) struct CompactScopedOutcome {
    kind: ScopeKind,
    amounts: CompactAmounts,
}

impl From<CompactScopedOutcome> for ScopedOutcome {
    fn from(scope: CompactScopedOutcome) -> Self {
        Self {
            kind: scope.kind,
            amounts: ScopeAmounts::Compact(scope.amounts),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum ScopeAmounts {
    Compact(CompactAmounts),
    Wide(WideAmounts),
}

impl ScopeAmounts {
    fn compare(&self, other: &Self, field: OutcomeAmount) -> Ordering {
        fn compact_to_wide(
            compact: [u8; size_of::<u16>()],
            wide: [u8; size_of::<u64>()],
        ) -> Ordering {
            let (leading, tail) = wide.split_at(size_of::<u64>() - size_of::<u16>());
            if leading.iter().any(|byte| *byte != 0) {
                Ordering::Less
            } else {
                compact.as_slice().cmp(tail)
            }
        }
        match (self, other) {
            (Self::Compact(left), Self::Compact(right)) => field.pick(left).cmp(field.pick(right)),
            (Self::Wide(left), Self::Wide(right)) => field.pick(left).cmp(field.pick(right)),
            (Self::Compact(left), Self::Wide(right)) => {
                compact_to_wide(*field.pick(left), *field.pick(right))
            }
            (Self::Wide(left), Self::Compact(right)) => {
                compact_to_wide(*field.pick(right), *field.pick(left)).reverse()
            }
        }
    }
}

impl OutcomeAmount {
    fn pick<T>(self, [limit, figure]: &[T; 2]) -> &T {
        match self {
            Self::Limit => limit,
            Self::Figure => figure,
        }
    }
}

impl Ord for ScopedOutcome {
    fn cmp(&self, other: &Self) -> Ordering {
        self.kind
            .operation()
            .cmp(&other.kind.operation())
            .then_with(|| self.amounts.compare(&other.amounts, OutcomeAmount::Limit))
            .then_with(|| self.kind.is_lower_bound().cmp(&other.kind.is_lower_bound()))
            .then_with(|| self.amounts.compare(&other.amounts, OutcomeAmount::Figure))
    }
}

impl PartialOrd for ScopedOutcome {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl ScopedOutcome {
    const EMPTY_SLOT: Self = Self {
        kind: ScopeKind::HeaderExact,
        amounts: ScopeAmounts::Compact([0_u16.to_be_bytes(); 2]),
    };

    pub(in crate::derived::storage) fn from_outcome(outcome: NamespaceUnverified) -> Self {
        Self::new(outcome.operation, outcome.limit, outcome.figure)
    }

    pub(in crate::derived::storage) fn new(
        operation: UnverifiedOperation,
        limit: u64,
        figure: UnverifiedFigure,
    ) -> Self {
        let bytes = figure.bytes();
        let amounts = match (u16::try_from(limit), u16::try_from(bytes)) {
            (Ok(limit), Ok(bytes)) => {
                ScopeAmounts::Compact([limit.to_be_bytes(), bytes.to_be_bytes()])
            }
            _ => ScopeAmounts::Wide([limit.to_be_bytes(), bytes.to_be_bytes()]),
        };
        let kind = ScopeKind::new(operation, matches!(figure, UnverifiedFigure::LowerBound(_)));
        Self { kind, amounts }
    }

    /// Inline slots retain their active payload. Allocated vector capacity
    /// still covers the full width of every slot.
    pub(in crate::derived::storage) const fn inline_bytes(&self) -> usize {
        size_of::<Self>()
            - match self.amounts {
                ScopeAmounts::Compact(_) => size_of::<WideAmounts>() - size_of::<CompactAmounts>(),
                ScopeAmounts::Wide(_) => 0,
            }
    }

    /// Projects the narrow representation when both original amounts fit.
    pub(in crate::derived::storage) const fn compact(self) -> Option<CompactScopedOutcome> {
        let ScopeAmounts::Compact(amounts) = self.amounts else {
            return None;
        };
        Some(CompactScopedOutcome {
            kind: self.kind,
            amounts,
        })
    }

    pub(in crate::derived::storage) fn with_namespace(
        &self,
        namespace: NamespaceId,
    ) -> NamespaceUnverified {
        let (operation, limit, figure) = self.fields();
        NamespaceUnverified {
            namespace,
            operation,
            limit,
            figure,
        }
    }

    pub(in crate::derived::storage) fn fields(
        &self,
    ) -> (UnverifiedOperation, u64, UnverifiedFigure) {
        let [limit, bytes] = match &self.amounts {
            ScopeAmounts::Compact(amounts) => {
                amounts.map(|amount| u64::from(u16::from_be_bytes(amount)))
            }
            ScopeAmounts::Wide(amounts) => amounts.map(u64::from_be_bytes),
        };
        let figure = if self.kind.is_lower_bound() {
            UnverifiedFigure::LowerBound(bytes)
        } else {
            UnverifiedFigure::Exact(bytes)
        };
        (self.kind.operation(), limit, figure)
    }
}

// A namespace can retain separate refusals from both role reads, its physical
// header and item checks, and the family's attestation check.
pub(in crate::derived::storage) const INLINE_OUTCOMES: usize = 5;
const _: () = assert!(INLINE_OUTCOMES <= u8::MAX as usize);
type InlineSlots = [ScopedOutcome; INLINE_OUTCOMES];

#[derive(Debug)]
enum ScopedOutcomes {
    Inline { slots: InlineSlots, len: u8 },
    More(Vec<ScopedOutcome>),
}

impl ScopedOutcomes {
    const fn new() -> Self {
        Self::Inline {
            slots: [ScopedOutcome::EMPTY_SLOT; INLINE_OUTCOMES],
            len: 0,
        }
    }

    fn entries(&self) -> &[ScopedOutcome] {
        match self {
            Self::Inline { slots, len } => admitted_scopes(slots, *len),
            Self::More(outcomes) => outcomes,
        }
    }

    fn retire_storage(&mut self) -> u64 {
        match self {
            Self::Inline { slots, len } => {
                let bytes = admitted_scopes(slots, *len)
                    .iter()
                    .map(ScopedOutcome::inline_bytes)
                    .sum::<usize>();
                *len = 0;
                bytes as u64
            }
            Self::More(outcomes) => {
                // This was charged before every allocation or growth.
                let bytes = size_of::<Vec<ScopedOutcome>>()
                    + outcomes.capacity() * size_of::<ScopedOutcome>();
                drop(std::mem::take(outcomes));
                bytes as u64
            }
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "The inline length changes only after inserting or consuming a checked slot"
)]
fn admitted_scopes(slots: &InlineSlots, len: u8) -> &[ScopedOutcome] {
    slots
        .get(..usize::from(len))
        .expect("the active scopes are within the inline array")
}

enum AssessmentReservation<'scope, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Owned(MemoryReservation<'memory, 'resources, A>),
    Census(&'scope mut MemoryReservation<'memory, 'resources, A>),
}

impl<'memory, 'resources, A> AssessmentReservation<'_, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    fn workspace(&self) -> &'memory ScopedMemory<'resources, A> {
        match self {
            Self::Owned(reservation) => reservation.workspace(),
            Self::Census(parent) => parent.workspace(),
        }
    }

    fn grow(&mut self, allocated: u64) -> Result<ControlFlow<()>, JournalError> {
        match self {
            Self::Owned(reservation) => grow_projection_checked(reservation, allocated),
            Self::Census(parent) => grow_projection_checked(parent, allocated),
        }
    }

    fn shrink(&mut self, released: u64) -> bool {
        match self {
            Self::Owned(reservation) => reservation.shrink(released),
            Self::Census(parent) => parent.shrink(released),
        }
    }
}

/// One namespace's canonical distinct outcomes with their live original-account storage.
pub(in crate::derived::storage) struct NamespaceAssessment<
    'scope,
    'namespace,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    namespace: &'namespace NamespaceId,
    outcomes: ScopedOutcomes,
    reservation: AssessmentReservation<'scope, 'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> NamespaceAssessment<'_, '_, '_, '_, A> {
    const fn empty_bytes() -> usize {
        size_of::<Self>() - size_of::<InlineSlots>()
    }

    const fn borrowed_base_bytes() -> u64 {
        (Self::empty_bytes() - size_of::<MemoryReservation<'_, '_, A>>()
            + size_of::<&mut MemoryReservation<'_, '_, A>>()) as u64
    }
}

impl<A: ResourceAdmission + ?Sized> Drop for NamespaceAssessment<'_, '_, '_, '_, A> {
    fn drop(&mut self) {
        if let AssessmentReservation::Census(parent) = &mut self.reservation {
            // The outcomes are the only variable debit this exclusive loan
            // owns. Retire them before returning their bytes to the census.
            let bytes = Self::borrowed_base_bytes() + self.outcomes.retire_storage();
            let released = parent.shrink(bytes);
            debug_assert!(released);
        }
    }
}

impl<'scope, 'namespace, 'memory, 'resources, A>
    NamespaceAssessment<'scope, 'namespace, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) fn new(
        memory: &'memory ScopedMemory<'resources, A>,
        namespace: &'namespace NamespaceId,
    ) -> Result<Self, JournalError> {
        // The inline payload slots become live only when an outcome is retained.
        let empty_bytes = Self::empty_bytes() as u64;
        let reservation = memory
            .reserve(empty_bytes)
            .map_err(Into::<DerivedError>::into)?;
        Ok(Self {
            namespace,
            outcomes: ScopedOutcomes::new(),
            reservation: AssessmentReservation::Owned(reservation),
        })
    }

    /// Borrows the census reservation while the namespace uses its own admitted data.
    pub(super) fn new_in(
        namespace: &'namespace NamespaceId,
        parent: &'scope mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if grow_projection_checked(parent, Self::borrowed_base_bytes())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            namespace,
            outcomes: ScopedOutcomes::new(),
            reservation: AssessmentReservation::Census(parent),
        }))
    }

    pub(super) fn add(
        &mut self,
        outcome: NamespaceUnverified,
    ) -> Result<ControlFlow<()>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if &outcome.namespace != self.namespace {
            return Err(DerivedError::NonCanonical.into());
        }
        self.outcomes
            .insert(ScopedOutcome::from_outcome(outcome), &mut self.reservation)
    }

    fn add_granted_scope(
        &mut self,
        scope: ScopedOutcome,
        mut grant: MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<()>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // The original census already owns the namespace.
        let delivery = (size_of::<MemoryReservation<'_, '_, A>>() + scope.inline_bytes()) as u64;
        let released = grant.shrink(grant.retained_bytes() - delivery);
        debug_assert!(released);
        self.outcomes.insert(scope, &mut self.reservation)
    }

    /// Delivers completed scopes while retiring each consumed inline slot.
    pub(in crate::derived::storage) fn drain_scopes(
        &mut self,
        visit: &mut impl FnMut(&NamespaceId, &[ScopedOutcome]) -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        match &mut self.outcomes {
            ScopedOutcomes::Inline { slots, len } => {
                while *len != 0 {
                    let entries = slots
                        .get_mut(..usize::from(*len))
                        .ok_or(DerivedError::UnreportedSourceInspection)?;
                    let scope = entries
                        .first()
                        .ok_or(DerivedError::UnreportedSourceInspection)?;
                    if crate::derived::projection_entry()?.is_break()
                        || visit(self.namespace, std::slice::from_ref(scope))?.is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    let retired = scope.inline_bytes() as u64;
                    entries.copy_within(1.., 0);
                    let vacant = entries
                        .last_mut()
                        .ok_or(DerivedError::UnreportedSourceInspection)?;
                    *vacant = ScopedOutcome::EMPTY_SLOT;
                    *len -= 1;
                    let released = self.reservation.shrink(retired);
                    debug_assert!(released);
                }
            }
            ScopedOutcomes::More(outcomes) => {
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                return visit(self.namespace, outcomes);
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    pub(in crate::derived::storage) fn metadata_verified(&self) -> bool {
        !self.outcomes.entries().iter().any(|outcome| {
            matches!(
                outcome.kind.operation(),
                UnverifiedOperation::HeaderValidation | UnverifiedOperation::AttestationRow
            )
        })
    }

    /// Emits complete ordered distinct outcomes, preserving a genuine consumer stop.
    pub(in crate::derived::storage) fn visit<Stopped>(
        &self,
        visit: &mut impl FnMut(NamespaceUnverified) -> Result<ControlFlow<Stopped>, JournalError>,
    ) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError> {
        let outcomes = self.outcomes.entries();
        if outcomes.is_empty() {
            return Ok(ControlFlow::Continue(ControlFlow::Continue(())));
        }
        let expanded = self
            .reservation
            .workspace()
            .reserve(size_of::<NamespaceUnverified>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _expanded = expanded.map_err(Into::<DerivedError>::into)?;
        for outcome in outcomes {
            if let ControlFlow::Break(stopped) = visit(outcome.with_namespace(*self.namespace))? {
                return Ok(ControlFlow::Continue(ControlFlow::Break(stopped)));
            }
        }
        Ok(ControlFlow::Continue(ControlFlow::Continue(())))
    }
}

impl ScopedOutcomes {
    fn insert<A>(
        &mut self,
        outcome: ScopedOutcome,
        reservation: &mut AssessmentReservation<'_, '_, '_, A>,
    ) -> Result<ControlFlow<()>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let Err(position) = self.entries().binary_search(&outcome) else {
            return Ok(ControlFlow::Continue(()));
        };
        match self {
            Self::Inline { slots, len } if usize::from(*len) < slots.len() => {
                let shifted = slots
                    .get_mut(position..=usize::from(*len))
                    .ok_or(DerivedError::UnreportedSourceInspection)?;
                let tail = shifted
                    .len()
                    .checked_sub(1)
                    .ok_or(DerivedError::UnreportedSourceInspection)?;
                let bytes = outcome.inline_bytes() as u64;
                if reservation.grow(bytes)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                shifted.copy_within(..tail, 1);
                let Some(slot) = shifted.first_mut() else {
                    let released = reservation.shrink(bytes);
                    debug_assert!(released);
                    return Err(DerivedError::UnreportedSourceInspection.into());
                };
                *slot = outcome;
                *len += 1;
            }
            Self::Inline { slots, .. } => {
                let count = INLINE_OUTCOMES + 1;
                let bytes = add(
                    storage_bytes(count)?,
                    size_of::<Vec<ScopedOutcome>>() as u64,
                )?;
                if reservation.grow(bytes)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let mut outcomes = Vec::new();
                if let Err(source) = outcomes.try_reserve_exact(count) {
                    let released = reservation.shrink(bytes);
                    debug_assert!(released);
                    return Err(DerivedError::NamespaceAssessmentAllocation { source }.into());
                }
                debug_assert_eq!(outcomes.capacity(), count);
                let retired = slots.iter().map(ScopedOutcome::inline_bytes).sum::<usize>() as u64;
                outcomes.extend_from_slice(slots);
                outcomes.insert(position, outcome);
                *self = Self::More(outcomes);
                let released = reservation.shrink(retired);
                debug_assert!(released);
            }
            Self::More(outcomes) => {
                if retain_additional(outcomes, reservation)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                outcomes.insert(position, outcome);
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

fn retain_additional<A>(
    outcomes: &mut Vec<ScopedOutcome>,
    reservation: &mut AssessmentReservation<'_, '_, '_, A>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if outcomes.len() == outcomes.capacity() {
        let count = outcomes
            .len()
            .checked_add(1)
            .ok_or(DerivedError::AccountingOverflow {
                current: outcomes.len() as u64,
                additional: 1,
            })?;
        let bytes = storage_bytes(count)?;
        let previous_bytes = storage_bytes(outcomes.capacity())?;
        if reservation.grow(bytes)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Err(source) = outcomes.try_reserve_exact(1) {
            let released = reservation.shrink(bytes);
            debug_assert!(released);
            return Err(DerivedError::NamespaceAssessmentAllocation { source }.into());
        }
        debug_assert_eq!(outcomes.capacity(), count);
        let released = reservation.shrink(previous_bytes);
        debug_assert!(released);
    }
    Ok(ControlFlow::Continue(()))
}

fn storage_bytes(count: usize) -> Result<u64, DerivedError> {
    let (multiplicand, multiplier) = (count as u64, size_of::<ScopedOutcome>() as u64);
    multiplicand.checked_mul(multiplier).ok_or_else(|| {
        ResourceBoundError::MultiplicationOverflow {
            bound: ResourceBound::PassMemory,
            multiplicand,
            multiplier,
            maximum: u64::MAX,
        }
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UnverifiedFigure, UnverifiedOperation};
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn allocator_refusal_cannot_establish_stored_damage() {
        let source = Vec::<u8>::new().try_reserve_exact(usize::MAX).unwrap_err();
        let refusal = DerivedError::NamespaceAssessmentAllocation { source };
        assert!(refusal.prevents_damage_attribution());
        assert!(std::error::Error::source(&refusal).is_some());
    }

    #[test]
    fn distinct_operations_are_emitted_in_order_and_stops_remain_exact() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let namespace = NamespaceId::new(InputIdentity::of_content(b"ordered-outcomes"));
        let outcome = |operation| NamespaceUnverified {
            namespace,
            operation,
            limit: 100,
            figure: UnverifiedFigure::LowerBound(101),
        };
        let mut assessment = NamespaceAssessment::new(&memory, &namespace).unwrap();
        assert!(
            assessment
                .add(outcome(UnverifiedOperation::RowValidation))
                .unwrap()
                .is_continue()
        );
        assert!(
            assessment
                .add(outcome(UnverifiedOperation::AttestationRow))
                .unwrap()
                .is_continue()
        );
        assert!(
            assessment
                .add(outcome(UnverifiedOperation::HeaderValidation))
                .unwrap()
                .is_continue()
        );
        let mut observed = Vec::new();
        let stopped = assessment
            .visit(&mut |entry| {
                observed.push(entry.operation);
                if observed.len() == 2 {
                    Ok(ControlFlow::Break(()))
                } else {
                    Ok(ControlFlow::Continue(()))
                }
            })
            .unwrap();
        assert_eq!(stopped, ControlFlow::Continue(ControlFlow::Break(())));
        assert_eq!(
            observed,
            [
                UnverifiedOperation::HeaderValidation,
                UnverifiedOperation::AttestationRow
            ]
        );
        let extra = [
            (100, UnverifiedFigure::Exact(u64::MAX)),
            (90, UnverifiedFigure::LowerBound(110)),
            (100, UnverifiedFigure::LowerBound(256)),
            (100, UnverifiedFigure::LowerBound(u64::MAX)),
            (u64::from(u16::MAX) + 1, UnverifiedFigure::LowerBound(256)),
        ]
        .map(|(limit, figure)| NamespaceUnverified {
            limit,
            figure,
            ..outcome(UnverifiedOperation::AttestationRow)
        });
        for entry in extra.into_iter().rev().chain(extra) {
            assert!(assessment.add(entry).unwrap().is_continue());
        }
        let mut expected = [
            outcome(UnverifiedOperation::HeaderValidation),
            outcome(UnverifiedOperation::AttestationRow),
            outcome(UnverifiedOperation::RowValidation),
            extra[0],
            extra[1],
            extra[2],
            extra[3],
            extra[4],
        ];
        expected.sort_unstable();
        let mut all = Vec::new();
        assert!(
            assessment
                .visit(&mut |entry| {
                    all.push(entry);
                    Ok(ControlFlow::<()>::Continue(()))
                })
                .unwrap()
                .is_continue()
        );
        assert_eq!(all, expected);
        drop(assessment);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_census_assessment_releases_only_its_own_part_of_the_reservation() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut parent = memory.reserve(17).unwrap();
        let namespace = NamespaceId::new(InputIdentity::of_content(b"shared namespace outcome"));
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let ControlFlow::Continue(mut assessment) =
                NamespaceAssessment::new_in(&namespace, &mut parent).unwrap()
            else {
                panic!("assessment admission stopped");
            };
            let observation = NamespaceUnverified {
                namespace,
                operation: UnverifiedOperation::HeaderValidation,
                limit: 100,
                figure: UnverifiedFigure::LowerBound(101),
            };
            assert!(assessment.add(observation).unwrap().is_continue());
            assert!(memory.retained_bytes() > 17);
            panic!("unwind while the assessment owns part of the census reservation");
        }));
        assert!(unwind.is_err());
        assert_eq!(memory.retained_bytes(), 17);
        {
            let ControlFlow::Continue(mut assessment) =
                NamespaceAssessment::new_in(&namespace, &mut parent).unwrap()
            else {
                panic!("assessment admission stopped");
            };
            let entry = |operation| NamespaceUnverified {
                namespace,
                operation,
                limit: 100,
                figure: UnverifiedFigure::LowerBound(101),
            };
            let wide = NamespaceUnverified {
                figure: UnverifiedFigure::LowerBound(u64::MAX),
                ..entry(UnverifiedOperation::RowValidation)
            };
            let compact = entry(UnverifiedOperation::AttestationRow);
            let before_entries = memory.retained_bytes();
            assert!(assessment.add(wide).unwrap().is_continue());
            let after_wide = memory.retained_bytes();
            assert!(assessment.add(compact).unwrap().is_continue());
            let before_delivery = memory.retained_bytes();
            assert_eq!(
                after_wide - before_entries,
                size_of::<ScopedOutcome>() as u64
            );
            let inactive = (size_of::<WideAmounts>() - size_of::<CompactAmounts>()) as u64;
            assert_eq!(
                before_delivery - after_wide,
                size_of::<ScopedOutcome>() as u64 - inactive
            );
            let mut delivered = Vec::new();
            let stopped = assessment
                .drain_scopes(&mut |namespace, scopes| {
                    assert_eq!(scopes.len(), 1);
                    delivered.push(scopes[0].with_namespace(*namespace));
                    Ok(if delivered.len() == 1 {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    })
                })
                .unwrap();
            assert!(stopped.is_break());
            assert_eq!(delivered, [compact, wide]);
            assert_eq!(memory.retained_bytes(), after_wide);
        }
        assert_eq!(memory.retained_bytes(), 17);
        drop(parent);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_spilled_census_releases_its_backing_and_keeps_the_sibling_debit() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut parent = memory.reserve(17).unwrap();
        let namespace = NamespaceId::new(InputIdentity::of_content(b"shared census spill"));
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let ControlFlow::Continue(mut assessment) =
                NamespaceAssessment::new_in(&namespace, &mut parent).unwrap()
            else {
                panic!("assessment admission stopped");
            };
            let entries = INLINE_OUTCOMES + 2;
            for index in 0..entries {
                let count = index as u64 + 100;
                let outcome = NamespaceUnverified {
                    namespace,
                    operation: UnverifiedOperation::RowValidation,
                    limit: count,
                    figure: UnverifiedFigure::LowerBound(count + 1),
                };
                assert!(assessment.add(outcome).unwrap().is_continue());
            }
            let ScopedOutcomes::More(outcomes) = &assessment.outcomes else {
                panic!("the borrowed assessment must spill and grow again");
            };
            assert_eq!(outcomes.len(), entries);
            assert!(memory.retained_bytes() > 17);
            panic!("unwind while the borrowed assessment has a live allocation");
        }));
        assert!(
            matches!(unwind, Err(payload) if payload.downcast_ref::<&str>()
            == Some(&"unwind while the borrowed assessment has a live allocation"))
        );
        assert_eq!(parent.retained_bytes(), 17);
        assert_eq!(memory.retained_bytes(), 17);
    }
}
