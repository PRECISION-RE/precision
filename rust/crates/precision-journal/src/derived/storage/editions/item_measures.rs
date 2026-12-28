use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreError, StoreRead, VisitOutcome};
use precision_wire_model::{ProjectionError, projection_checkpoint, projection_checkpoint_after};

use super::ScopedOutcome;
use super::item_key::update_item_digest;
use super::location::EDITION_KEY_BYTES;
use super::source_key::EditionSourceKey;
use super::source_partition::{visit_source_range, visit_source_rows};
use crate::derived::FamilyTables;
use crate::derived::accounting::{AccountingOverflow, add, checked_add};
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::kind_counts::KindCounts;
use crate::derived::storage::namespace_rows::RowsDigest;
use crate::derived::storage::{NamespaceUnverified, RowKind};
use crate::{DerivedError, JournalError};

/// Fixed item measures and scoped validation state with their retained admission.
#[derive(Debug)]
pub(super) struct ReservedItemMeasures<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) digest: InputIdentity,
    pub(super) counts: KindCounts,
    pub(super) bytes: u64,
    pub(super) memory: u64,
    pub(super) bytes_verified: bool,
    pub(super) unverified: Option<NamespaceUnverified>,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

/// The scoped item outcome after its source traversal and measurements retire.
#[derive(Debug)]
pub(super) struct ReservedItemOutcome<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    scope: Option<ScopedOutcome>,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ReservedItemOutcome<'memory, 'resources, A>
{
    pub(super) fn from_grant(
        scope: Option<ScopedOutcome>,
        mut reservation: MemoryReservation<'memory, 'resources, A>,
    ) -> Self {
        let retired = reservation.retained_bytes() - size_of::<Self>() as u64;
        let released = reservation.shrink(retired);
        debug_assert!(released);
        Self { scope, reservation }
    }

    pub(super) fn into_parts(
        self,
    ) -> (
        Option<ScopedOutcome>,
        MemoryReservation<'memory, 'resources, A>,
    ) {
        (self.scope, self.reservation)
    }
}

/// Validation custody shared by a full logical measurement and an unowned census.
pub(super) trait ItemVerification {
    fn has_unverified_items(&self) -> bool;
    fn retain_unverified_item(
        &mut self,
        outcome: NamespaceUnverified,
        affects_byte_measurement: bool,
    );
}

impl<A: ResourceAdmission + ?Sized> ItemVerification for ReservedItemMeasures<'_, '_, A> {
    fn has_unverified_items(&self) -> bool {
        self.unverified.is_some()
    }

    fn retain_unverified_item(
        &mut self,
        outcome: NamespaceUnverified,
        affects_byte_measurement: bool,
    ) {
        if self.unverified.is_none() {
            self.unverified = Some(outcome);
        }
        if affects_byte_measurement {
            self.bytes_verified = false;
        }
    }
}

impl ItemVerification for Option<ScopedOutcome> {
    fn has_unverified_items(&self) -> bool {
        self.is_some()
    }

    fn retain_unverified_item(&mut self, outcome: NamespaceUnverified, _: bool) {
        if self.is_none() {
            *self = Some(ScopedOutcome::from_outcome(outcome));
        }
    }
}

impl<A: ResourceAdmission + ?Sized> ReservedItemMeasures<'_, '_, A> {
    /// Exchanges the consumed measurements for the earlier terminal diagnostic.
    pub(super) fn into_failure<const OWNED_CAUSE_BYTES: usize>(
        self,
        select: impl FnOnce(InputIdentity) -> JournalError,
    ) -> JournalError {
        const {
            assert!(size_of::<Self>() >= size_of::<JournalError>() + OWNED_CAUSE_BYTES);
        }
        let Self {
            digest,
            reservation: _reservation,
            ..
        } = self;
        select(digest)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ReservedItemMeasures<'memory, 'resources, A>
{
    pub(super) fn into_outcome(
        self,
        namespace: &precision_claims::NamespaceId,
    ) -> Result<ControlFlow<(), ReservedItemOutcome<'memory, 'resources, A>>, JournalError> {
        if self
            .unverified
            .is_some_and(|outcome| &outcome.namespace != namespace)
        {
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Err(DerivedError::NonCanonical.into());
        }
        let scope = self.unverified.map(ScopedOutcome::from_outcome);
        Ok(ControlFlow::Continue(ReservedItemOutcome::from_grant(
            scope,
            self.reservation,
        )))
    }
}

/// Measures the complete original logical frame before semantic or index refusals.
///
/// # Errors
/// Original arithmetic, admission, checkpoint or backend refusal.
pub(super) fn measure_items<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedItemMeasures<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if item_measure_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let measuring = (size_of::<RowsDigest>()
        + size_of::<KindCounts>()
        + size_of::<(u64, u64)>()
        + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let result = size_of::<ReservedItemMeasures<'_, '_, A>>() as u64;
    let handoff = (measuring + size_of::<InputIdentity>() as u64).max(result);
    let reservation = memory.reserve(measuring);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut reservation = reservation.map_err(Into::<DerivedError>::into)?;
    let mut digest = RowsDigest::new();
    let mut counts = KindCounts::default();
    let mut bytes = 0;
    let mut value_bytes = 0;
    let outcome =
        visit_measured_items(reader, tables, source, memory, checkpoint, |key, value| {
            update_item_digest(source.namespace_digest(), key, &mut digest, value);
            bytes = add(bytes, add(key.len() as u64, value.len() as u64)?)?;
            value_bytes = add(value_bytes, value.len() as u64)?;
            if let Some(kind) = key
                .get(EDITION_KEY_BYTES)
                .copied()
                .and_then(RowKind::from_tag)
            {
                let count = counts.counter_mut(kind);
                *count = add(*count, 1)?;
            }
            Ok(ControlFlow::Continue(()))
        })?;
    if outcome.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if grow_projection_checked(&mut reservation, handoff - measuring)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let digest = digest.finish();
    let released = reservation.shrink(handoff - result);
    debug_assert!(released);
    Ok(ControlFlow::Continue(ReservedItemMeasures {
        digest,
        counts,
        bytes,
        memory: value_bytes,
        bytes_verified: true,
        unverified: None,
        reservation,
    }))
}

/// Counts the checked aggregate when census has no producing measurement to compare.
/// The caller's original frame remains responsible for the sum through the index walk.
pub(super) fn measure_census_item_bytes<A, C>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    original: &[u8; EDITION_KEY_BYTES],
    frame: &mut MemoryReservation<'_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), C>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    C: Into<JournalError>,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if check_census_checkpoint(checkpoint)
        .map_err(CensusRowFailure::into_journal)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let retired = frame.shrink(census_checkpoint_bytes::<C>() as u64);
    debug_assert!(retired);
    if grow_projection_checked(frame, size_of::<u64>() as u64)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut bytes = 0;
    let table = tables.items()?;
    let visit = |key: &[u8], value: &[u8]| {
        if check_census_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let length = checked_add(key.len() as u64, value.len() as u64)
            .map_err(CensusRowFailure::Overflow)?;
        bytes = checked_add(bytes, length).map_err(CensusRowFailure::Overflow)?;
        Ok(ControlFlow::Continue(()))
    };
    if projection_checkpoint()
        .map_err(crate::derived::storage::stored_row::row_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    // The accumulator's empty control tag can coexist with the raw
    // checkpoint and its projection result. Later the selected visitor
    // result stays live until the backend returns.
    let during_checkpoint = size_of::<ControlFlow<()>>() + census_checkpoint_bytes::<C>();
    let backend_reply = size_of::<Result<VisitOutcome, StoreError>>()
        + size_of::<Result<ControlFlow<()>, CensusRowFailure<C>>>();
    let workspace = |guard| {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<&[u8; EDITION_KEY_BYTES]>(),
                size_of_val(&visit),
                guard,
                during_checkpoint.max(backend_reply),
            ],
        )
        .map_err(DerivedError::from)
    };
    if frame
        .workspace()
        .admission()
        .live_memory_admission_is_passive()
    {
        // The original guard can hold the temporary visit without starting
        // another registration. Its fixed count remains after the visit.
        frame
            .grow(workspace(size_of::<&mut MemoryReservation<'_, '_, A>>())?)
            .map_err(Into::<DerivedError>::into)?;
        match visit_source_range(reader, table, original, visit)? {
            ControlFlow::Continue(result) => result.map_err(CensusRowFailure::into_journal)?,
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
        let retained = (size_of::<MemoryReservation<'_, '_, A>>() + size_of::<u64>()) as u64;
        let released = frame.shrink(frame.retained_bytes() - retained);
        debug_assert!(released);
        return Ok(ControlFlow::Continue(bytes));
    }

    let _scan = frame
        .workspace()
        .reserve(workspace(size_of::<MemoryReservation<'_, '_, A>>())?)
        .map_err(Into::<DerivedError>::into)?;
    match visit_source_range(reader, table, original, visit)? {
        ControlFlow::Continue(result) => result
            .map(|()| ControlFlow::Continue(bytes))
            .map_err(CensusRowFailure::into_journal),
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
    }
}

enum CensusRowFailure<C> {
    Checkpoint(C),
    Projection(ProjectionError),
    Overflow(AccountingOverflow),
}

impl<C: Into<JournalError>> CensusRowFailure<C> {
    fn into_journal(self) -> JournalError {
        match self {
            Self::Checkpoint(source) => source.into(),
            Self::Projection(source) => DerivedError::from(source).into(),
            Self::Overflow(source) => DerivedError::from(source).into(),
        }
    }
}

pub(super) const fn census_checkpoint_bytes<C>() -> usize {
    // The enclosing guard discards a tentative callback reply before yielding
    // its own fault. Either result occupies the same returning stage.
    size_of::<Result<ControlFlow<(), Result<(), C>>, ProjectionError>>()
}

fn check_census_checkpoint<C>(
    checkpoint: &mut impl FnMut() -> Result<(), C>,
) -> Result<ControlFlow<()>, CensusRowFailure<C>> {
    match projection_checkpoint_after(checkpoint()).map_err(CensusRowFailure::Projection)? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(checked) => checked
            .map(ControlFlow::Continue)
            .map_err(CensusRowFailure::Checkpoint),
    }
}

fn item_measure_checkpoint(
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let checked = checkpoint();
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    checked?;
    Ok(ControlFlow::Continue(()))
}

fn visit_measured_items<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    visit_source_rows(
        reader,
        tables.items()?,
        source,
        memory,
        move |key, value| {
            let checked = checkpoint();
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checked?;
            visit(key, value)
        },
    )
}
