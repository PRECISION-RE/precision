use std::ops::{Bound, ControlFlow};

use precision_claims::Claim;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{SnapshotValues, StoreError, StoreRead, TableName};

use super::claim_source::{
    ClaimIndexElement, read_claim_element_span, read_claim_index_checked, read_item_claim_checked,
};
use super::index_validation::{validate_indexes, validate_owner, validate_stored_element_indexes};
use super::item_continuation::ReservedItemKey;
use super::item_key::{EditionItemKey, MAX_ITEM_KEY_BYTES};
use super::item_measures::ItemVerification;
#[cfg(test)]
use super::item_measures::ReservedItemMeasures;
use super::item_models::ValidatedItemModels;
use super::location::EDITION_KEY_BYTES;
use super::source_key::EditionSourceKey;
use crate::derived::FamilyTables;
use crate::derived::accounting::add;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::prepared_range::next_prepared;
use crate::derived::storage::stored_row::row_failure;
use crate::derived::storage::{NamespaceUnverified, RowKind, UnverifiedOperation};
use crate::{DerivedError, JournalError};

const CLAIM_PREFIX_BYTES: usize = EDITION_KEY_BYTES + size_of::<u8>();
type ClaimDigest = [u8; RowKind::Claim.item_width()];
type SubjectReply = Result<ControlFlow<(), PreparedClaimSubject>, JournalError>;

#[cfg(test)]
pub(super) enum ClaimIndexSource<
    'view,
    'resources,
    Reader: StoreRead + ?Sized,
    A: ResourceAdmission + ?Sized,
> {
    Full(&'view [Claim]),
    Validated(
        &'view ValidatedItemModels<'view, 'resources, Reader, A>,
        &'view [Claim],
    ),
}

#[derive(Clone, Copy)]
enum ClaimModelRead<'view> {
    Checked {
        candidates: &'view [Claim],
        stable_view: bool,
    },
    PreviouslyValidated {
        candidates: &'view [Claim],
        exact_submissions: bool,
    },
}

impl<'view> ClaimModelRead<'view> {
    fn select<A, Reader>(
        reader: &Reader,
        tables: &FamilyTables,
        source: EditionSourceKey<'_>,
        candidates: &'view [Claim],
        proof: Option<&ValidatedItemModels<'_, '_, Reader, A>>,
        memory: &ScopedMemory<'_, A>,
    ) -> Self
    where
        A: ResourceAdmission + ?Sized,
        Reader: StoreRead + ?Sized,
    {
        if let Some(proof) = proof.filter(|proof| proof.covers(reader, tables, source, memory)) {
            return Self::PreviouslyValidated {
                candidates,
                exact_submissions: proof.proves_exact_submissions(candidates),
            };
        }
        Self::Checked {
            candidates,
            stable_view: reader.has_stable_read_view(),
        }
    }
}

struct PreparedClaim<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    key: ReservedItemKey<'memory, 'resources, A>,
    subject: PreparedClaimSubject,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

enum PreparedClaimSubject {
    Pending,
    Verified(ClaimIndexElement),
    Unverified(NamespaceUnverified),
}

impl<'memory, 'resources, A> PreparedClaim<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    const RECEIVING_BYTES: usize = size_of::<Self>()
        - size_of::<ReservedItemKey<'memory, 'resources, A>>()
        + size_of::<&ClaimDigest>();

    fn read(
        source: EditionSourceKey<'_>,
        key: &[u8],
        value: Option<&[u8]>,
        models: ClaimModelRead<'_>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let mut reservation = memory
            .reserve(Self::RECEIVING_BYTES as u64)
            .map_err(Into::<DerivedError>::into)?;
        let parsed = EditionItemKey::read_with_source(key, source).map_err(row_failure)?;
        if parsed.kind() != RowKind::Claim {
            return Err(DerivedError::RowKeyMismatch {
                namespace: source.namespace(),
            }
            .into());
        }
        let continuation = <&[u8; MAX_ITEM_KEY_BYTES]>::try_from(key)
            .map_err(|_| DerivedError::UnreportedSourceInspection)?;
        let key = ReservedItemKey::copy_full_key(continuation, memory)?;
        let claim = parsed
            .suffix()
            .try_into()
            .map_err(|_| DerivedError::UnreportedSourceInspection)?;
        let subject = if let Some(value) = value {
            let ControlFlow::Continue(subject) =
                Self::read_subject(source, value, claim, models, memory, checkpoint, 0)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            subject
        } else {
            PreparedClaimSubject::Pending
        };
        // The continuation holds the original digest for all later index reads.
        let retired = reservation.shrink(size_of::<&ClaimDigest>() as u64);
        debug_assert!(retired);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            key,
            subject,
            reservation,
        }))
    }

    fn read_subject(
        source: EditionSourceKey<'_>,
        value: &[u8],
        claim: &ClaimDigest,
        models: ClaimModelRead<'_>,
        memory: &ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        pending_reply: usize,
    ) -> Result<ControlFlow<(), PreparedClaimSubject>, JournalError> {
        let checkpoint_refused = std::cell::Cell::new(false);
        let checkpoint_frame = memory.reserve(size_of_val(&checkpoint_refused) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _checkpoint_frame = checkpoint_frame.map_err(Into::<DerivedError>::into)?;
        let check = || {
            let result = checkpoint();
            if result.is_err() {
                checkpoint_refused.set(true);
            }
            result
        };
        let outcome =
            read_index_element(source, value, claim, models, memory, &check, pending_reply);
        match outcome {
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Ok(ControlFlow::Continue(_)) if checkpoint_refused.get() => {
                Err(DerivedError::UnreportedSourceInspection.into())
            }
            Ok(ControlFlow::Continue(element)) => Ok(ControlFlow::Continue(
                PreparedClaimSubject::Verified(element),
            )),
            Err(JournalError::Derived(refusal)) if !checkpoint_refused.get() => {
                Self::unverified_subject(source, refusal).map(ControlFlow::Continue)
            }
            Err(other) => Err(other),
        }
    }

    fn unverified_subject(
        source: EditionSourceKey<'_>,
        refusal: DerivedError,
    ) -> Result<PreparedClaimSubject, JournalError> {
        let subject = NamespaceUnverified::of_refusal(
            source.namespace(),
            UnverifiedOperation::RowValidation,
            &refusal,
        )
        .ok_or(refusal)?;
        Ok(PreparedClaimSubject::Unverified(subject))
    }

    fn read_exact_subject(
        &mut self,
        (exact, table): (&dyn SnapshotValues, TableName<'_>),
        source: EditionSourceKey<'_>,
        models: ClaimModelRead<'_>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        debug_assert!(matches!(self.subject, PreparedClaimSubject::Pending));
        let memory = self.reservation.workspace();
        let key = self.key.as_slice();
        let claim = claim_suffix(key)?;
        let checkpoint = std::cell::RefCell::new(checkpoint);
        let mut result: Option<SubjectReply> = None;
        let mut receive = |value: &[u8]| {
            // The exact backend's admitted reply is still empty while the
            // checked source receives either its result or original refusal.
            let pending_reply = if result.is_none() {
                size_of::<Option<SubjectReply>>() - size_of::<Option<()>>()
            } else {
                0
            };
            result = Some(Self::read_subject(
                source,
                value,
                claim,
                models,
                memory,
                &|| checkpoint.borrow_mut()(),
                pending_reply,
            ));
        };
        // The slot reserved for the subject is empty during the exact value visit.
        let result_extra = size_of::<Option<SubjectReply>>().max(size_of::<PreparedClaimSubject>())
            - size_of::<PreparedClaimSubject>();
        let active = (result_extra
            + size_of::<Result<(), StoreError>>()
            + size_of_val(&receive)
            + size_of_val(&checkpoint)
            + size_of::<&mut dyn FnMut(&[u8])>()) as u64;
        match grow_projection_checked(&mut self.reservation, active) {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(JournalError::Derived(refusal)) => {
                self.subject = Self::unverified_subject(source, refusal)?;
                return Ok(ControlFlow::Continue(()));
            }
            Err(other) => return Err(other),
        }
        exact.visit_value(table, key, &mut receive)?;
        let released = self.reservation.shrink(active - result_extra as u64);
        debug_assert!(released);
        let result = result.ok_or_else(|| DerivedError::RowKeyMismatch {
            namespace: source.namespace(),
        })?;
        let ControlFlow::Continue(subject) = result? else {
            return Ok(ControlFlow::Break(()));
        };
        self.subject = subject;
        let released = self.reservation.shrink(result_extra as u64);
        debug_assert!(released);
        crate::derived::projection_entry()
    }
}

fn claim_suffix(key: &[u8]) -> Result<&ClaimDigest, DerivedError> {
    key.get(CLAIM_PREFIX_BYTES..)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(DerivedError::UnreportedSourceInspection)
}

fn read_index_element<A>(
    source: EditionSourceKey<'_>,
    value: &[u8],
    claim: &ClaimDigest,
    models: ClaimModelRead<'_>,
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending_reply: usize,
) -> Result<ControlFlow<(), ClaimIndexElement>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let candidates = match models {
        ClaimModelRead::PreviouslyValidated {
            candidates,
            exact_submissions,
        } => {
            if !candidates.is_empty()
                && crate::derived::checked_checkpoint(&mut checkpoint)?.is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            if exact_submissions
                && let Ok(index) =
                    candidates.binary_search_by(|candidate| candidate.id().digest().cmp(claim))
            {
                let candidate = candidates
                    .get(index)
                    .ok_or(DerivedError::UnreportedSourceInspection)?;
                let element = candidate.content().element();
                return Ok(ControlFlow::Continue(ClaimIndexElement::Typed(element)));
            }
            match read_claim_element_span(value, memory, checkpoint)? {
                ControlFlow::Continue(Some(span)) => {
                    return Ok(ControlFlow::Continue(ClaimIndexElement::Stored(span)));
                }
                ControlFlow::Continue(None) => candidates,
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            }
        }
        ClaimModelRead::Checked {
            candidates,
            stable_view,
        } => {
            if stable_view {
                let ControlFlow::Continue(prepared) = read_stable_index_element(
                    source,
                    value,
                    claim,
                    candidates,
                    memory,
                    checkpoint,
                    pending_reply,
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if let Some(element) = prepared {
                    return Ok(ControlFlow::Continue(element));
                }
            }
            candidates
        }
    };
    let ControlFlow::Continue(prepared) =
        read_item_claim_checked(value, claim, candidates, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if prepared.id().digest() != claim {
        return Err(DerivedError::RowKeyMismatch {
            namespace: source.namespace(),
        }
        .into());
    }
    Ok(ControlFlow::Continue(ClaimIndexElement::Typed(
        prepared.element(),
    )))
}

fn read_stable_index_element<A>(
    source: EditionSourceKey<'_>,
    value: &[u8],
    expected: &ClaimDigest,
    candidates: &[Claim],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    pending_reply: usize,
) -> Result<ControlFlow<(), Option<ClaimIndexElement>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let arguments = size_of::<&ClaimDigest>()
        + if pending_reply == 0 {
            0
        } else {
            size_of::<usize>()
        };
    let guard = size_of::<MemoryReservation<'_, '_, A>>();
    let projection = size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let preparing = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
        .max(size_of::<Option<A::Error>>() + projection)
        + arguments;
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = if pending_reply >= preparing {
        // The exact lookup's reply admits this check before the Claim read
        // starts using the same slot. The digest borrow moves into that read.
        let refusal = match memory.reserve(0) {
            Ok(empty) => {
                drop(empty);
                None
            }
            Err(source) => Some(source),
        };
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => {
                drop(refusal);
                return Err(DerivedError::from(source).into());
            }
        }
        if let Some(source) = refusal {
            return Err(Into::<DerivedError>::into(source).into());
        }
        None
    } else {
        let frame = memory.reserve((arguments + guard) as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Some(frame.map_err(Into::<DerivedError>::into)?)
    };
    let ControlFlow::Continue((identity_matches, element)) = read_claim_index_checked(
        value,
        expected,
        candidates,
        memory,
        checkpoint,
        pending_reply,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if element.is_some() && !identity_matches {
        return Err(DerivedError::RowKeyMismatch {
            namespace: source.namespace(),
        }
        .into());
    }
    Ok(ControlFlow::Continue(element))
}

/// Checks claim indexes after releasing each item range guard.
///
/// Actual source-workspace refusals preserve the owner-only lower bound.
///
/// # Errors
/// Original claim, index, cumulative admission, checkpoint or backend refusal.
fn verify_selected_claim_indexes<A, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    models: ClaimModelRead<'_>,
    memory: &ScopedMemory<'_, A>,
    measured: &mut impl ItemVerification,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    let mut frame = memory
        .reserve(selected_index_bytes::<A>())
        .map_err(Into::<DerivedError>::into)?;
    let mut initial_prefix = Some([0; CLAIM_PREFIX_BYTES]);
    let prefix = initial_prefix
        .as_mut()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    let (tag, edition) = prefix
        .split_last_mut()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    source.write_key(
        edition
            .try_into()
            .map_err(|_| DerivedError::UnreportedSourceInspection)?,
    );
    *tag = RowKind::Claim.tag();
    let mut previous: Option<ReservedItemKey<'_, '_, A>> = None;
    let mut bytes = 0;
    let exact = if matches!(
        models,
        ClaimModelRead::Checked {
            stable_view: true,
            ..
        }
    ) {
        reader.exact_value_reads()
    } else {
        None
    };
    if exact.is_some()
        && grow_projection_checked(&mut frame, size_of_val(&exact) as u64)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    loop {
        let mut prepared = None;
        let (bound, claim_prefix): (Bound<&[u8]>, &[u8]) = if let Some(key) = &previous {
            let bytes = key.as_slice();
            let prefix = bytes
                .get(..CLAIM_PREFIX_BYTES)
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            (Bound::Excluded(bytes), prefix)
        } else {
            let prefix = initial_prefix
                .as_ref()
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            (Bound::Included(prefix), prefix)
        };
        // The prepared claim already owns its key and subject reservations.
        // The backend reply carries only the completion signal and errors.
        let ControlFlow::Continue(next) =
            next_prepared(reader, tables.items()?, bound, memory, |key, value| {
                if !key.starts_with(claim_prefix) {
                    return Ok(ControlFlow::Continue(None));
                }
                let checked = checkpoint();
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                checked?;
                let checkpoint = std::cell::RefCell::new(&mut *checkpoint);
                let checkpoint_frame = memory.reserve(size_of_val(&checkpoint) as u64);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let _checkpoint_frame = checkpoint_frame.map_err(Into::<DerivedError>::into)?;
                let original = exact.is_none().then_some(value);
                Ok(
                    PreparedClaim::read(source, key, original, models, memory, &|| {
                        checkpoint.borrow_mut()()
                    })?
                    .map_continue(|row| {
                        prepared = Some(row);
                        Some(())
                    }),
                )
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(Some(())) = next else {
            return Ok(ControlFlow::Continue(bytes));
        };
        if initial_prefix.is_some() {
            initial_prefix = None;
            let retired = frame.shrink(size_of::<[u8; CLAIM_PREFIX_BYTES]>() as u64);
            debug_assert!(retired);
        }
        let mut row = prepared.ok_or(DerivedError::UnreportedSourceInspection)?;
        drop(previous.take());
        if let Some(exact) = exact {
            // The selected key and the exact value belong to the same stable view.
            // The previous key and range guard have ended before model validation.
            if row
                .read_exact_subject((exact, tables.items()?), source, models, checkpoint)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        let indexed = validate_prepared_claim(reader, tables, source, &row, memory, measured)?;
        bytes = add(bytes, indexed)?;
        previous = Some(row.key);
    }
}

fn selected_index_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    let prepared_slot = size_of::<Option<PreparedClaim<'_, '_, A>>>()
        - size_of::<PreparedClaim<'_, '_, A>>()
        + size_of::<&mut Option<PreparedClaim<'_, '_, A>>>();
    let previous_slot =
        size_of::<Option<ReservedItemKey<'_, '_, A>>>() - size_of::<ReservedItemKey<'_, '_, A>>();
    (size_of::<Option<[u8; CLAIM_PREFIX_BYTES]>>()
        + previous_slot
        + size_of::<(&[u8], &&[u8])>()
        + prepared_slot
        + size_of::<ClaimModelRead<'_>>()
        + size_of::<u64>()) as u64
}

fn validate_prepared_claim<A, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    row: &PreparedClaim<'_, '_, A>,
    memory: &ScopedMemory<'_, A>,
    measured: &mut impl ItemVerification,
) -> Result<u64, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    let claim = claim_suffix(row.key.as_slice())?;
    let indexed = match &row.subject {
        PreparedClaimSubject::Verified(ClaimIndexElement::Typed(element)) => {
            validate_indexes(reader, tables, source, claim, element, memory)?
        }
        PreparedClaimSubject::Verified(ClaimIndexElement::Stored(span)) => {
            validate_stored_element_indexes(
                reader,
                tables,
                source,
                claim,
                (row.key.as_slice(), span),
                memory,
            )?
        }
        PreparedClaimSubject::Unverified(refusal) => {
            measured.retain_unverified_item(*refusal, true);
            validate_owner(reader, tables, source, claim, memory)?
        }
        PreparedClaimSubject::Pending => {
            return Err(DerivedError::UnreportedSourceInspection.into());
        }
    };
    Ok(indexed)
}

pub(super) const fn claim_index_selection_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<ClaimModelRead<'_>>() + size_of::<&mut MemoryReservation<'_, '_, A>>()
}

/// Consumes the original item-model proof before visiting either index.
pub(super) fn verify_partition_claim_indexes<A, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    selection: (Option<ValidatedItemModels<'_, '_, Reader, A>>, &[Claim]),
    frame: &mut MemoryReservation<'_, '_, A>,
    measured: &mut impl ItemVerification,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    let memory = frame.workspace();
    let retired = size_of_val(&selection.0) + size_of::<&[Claim]>();
    let models = {
        let (proof, candidates) = selection;
        ClaimModelRead::select(reader, tables, source, candidates, proof.as_ref(), memory)
    };
    let released = frame.shrink(retired as u64);
    debug_assert!(released);
    verify_selected_claim_indexes(reader, tables, source, models, memory, measured, checkpoint)
}

#[cfg(test)]
pub(super) fn verify_claim_indexes<A, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    claims: &ClaimIndexSource<'_, '_, Reader, A>,
    memory: &ScopedMemory<'_, A>,
    measured: &mut impl ItemVerification,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    let (candidates, proof) = match *claims {
        ClaimIndexSource::Full(candidates) => (candidates, None),
        ClaimIndexSource::Validated(proof, candidates) => (candidates, Some(proof)),
    };
    let models = ClaimModelRead::select(reader, tables, source, candidates, proof, memory);
    verify_selected_claim_indexes(reader, tables, source, models, memory, measured, checkpoint)
}

#[cfg(test)]
mod tests;
