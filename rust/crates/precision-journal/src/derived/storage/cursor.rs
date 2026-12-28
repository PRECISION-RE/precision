//! Cursor reads of the derived rows: the rows of one kind below one namespace, and the index rows of every active
//! family.
//!
//! The full namespace read and the catalogue view decode through these readers, so each row shape has one owner.
//! A reader of one namespace is handed the tables of the family the namespace's route names; a reader of an index
//! resolves every row it emits through the route of the namespace the row names.

use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimId, NamespaceId, NativeQualification, ReadObservation};
use precision_project_format::decode_record;
use precision_resource_bounds::{ResourceBound, ResourceBounds, ScopedMemory};
use precision_store::StoreRead;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use super::editions::ObservedRows;
use super::editions::index_key::EditionIndexKey;
use super::editions::item_key::EditionItemKeyBytes;
use super::editions::location::EditionLocation;
use super::generation::ActiveFamilies;
use super::merge::merge_by_key;
use super::stored_row::row_failure;
use super::{NamespaceHeader, RowKind, keys, scan};
use crate::JournalError;
use crate::derived::{DerivedError, FamilyTables};

/// Namespace named by a header key, which is the namespace digest.
pub(crate) fn namespace_of_key(key: &[u8]) -> Result<NamespaceId, DerivedError> {
    let digest = key.try_into().map_err(|_| DerivedError::NonCanonical)?;
    Ok(namespace_from_digest(digest))
}

pub(super) fn namespace_from_digest(digest: &[u8; keys::NAMESPACE_KEY_LEN]) -> NamespaceId {
    NamespaceId::new(InputIdentity::from_digest(*digest))
}

/// Claims of the complete validated observed production.
pub(crate) fn read_claims(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), Vec<Claim>>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = ScopedMemory::new(bounds);
    // TODO: Inherit the enclosing cumulative byte/work/deadline checkpoint and result account.
    let ControlFlow::Continue(rows) =
        ObservedRows::read(reader, tables, namespace, &memory, &mut || Ok(()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(rows.claims(reader)?))
}

/// Read observations of one namespace, in ordinal order.
pub(crate) fn read_observations(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), Vec<ReadObservation>>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = ScopedMemory::new(bounds);
    // TODO: Inherit the enclosing cumulative byte/work/deadline checkpoint and result account.
    let ControlFlow::Continue(rows) =
        ObservedRows::read(reader, tables, namespace, &memory, &mut || Ok(()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(rows.ordinals(reader, RowKind::Read)?))
}

/// Qualification of one namespace, `None` when the header records no mapping.
pub(crate) fn read_qualification(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    header: &NamespaceHeader,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), Option<NativeQualification>>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = ScopedMemory::new(bounds);
    // TODO: Inherit the enclosing cumulative byte/work/deadline checkpoint and result account.
    let ControlFlow::Continue(rows) =
        ObservedRows::read(reader, tables, namespace, &memory, &mut || Ok(()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(rows.qualification(reader, header)?))
}

/// Claims of one encoded element through the element index, in namespace then claim key order.
///
/// Every active family's index is read and the rows are merged into key order, so the order does not depend on
/// which family holds which namespace. A row whose namespace routes to another family is refused.
pub(crate) fn read_element_claims(
    reader: &(impl StoreRead + ?Sized),
    families: &ActiveFamilies,
    element: &[u8],
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), Vec<Claim>>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = ScopedMemory::new(bounds);
    let mut lists = Vec::new();
    let mut retained = 0;
    let mut entries = 0;
    for tables in families {
        let mut claims = Vec::new();
        let visited =
            scan::visit_observed_index(reader, tables, Some(element), &memory, |source, index| {
                entries = bounds
                    .checked_total(ResourceBound::EntryCount, entries, 1)
                    .map_err(DerivedError::from)?;
                let claim =
                    read_indexed_claim(reader, tables, source, &index, bounds, &mut retained)?;
                if precision_project_format::encode_identity(&claim.content().element())
                    .map_err(DerivedError::from)?
                    != element
                {
                    return Err(DerivedError::RowKeyMismatch {
                        namespace: source.namespace,
                    }
                    .into());
                }
                claims.push((source.namespace, claim));
                Ok(())
            })?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        lists.push(claims);
    }
    // A namespace routes to one family, already ordered there by physical claim key.
    let ordered = merge_by_key(
        lists,
        |(namespace, _)| namespace.identity_ref().digest(),
        usize::try_from(entries).unwrap_or(usize::MAX),
    );
    Ok(ControlFlow::Continue(
        ordered.into_iter().map(|(_, claim)| claim).collect(),
    ))
}

/// The stored length counts against all claims retained by this lookup before decoding the row.
fn read_indexed_claim(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    source: EditionLocation,
    index: &EditionIndexKey<'_>,
    bounds: &ResourceBounds,
    retained: &mut u64,
) -> Result<Claim, JournalError> {
    let key =
        EditionItemKeyBytes::new(source, RowKind::Claim, index.claim()).map_err(row_failure)?;
    let mut result = None;
    reader.visit(tables.items()?, key.as_slice(), &mut |_, bytes| {
        result = Some(
            bounds
                .checked_total(ResourceBound::PassMemory, *retained, bytes.len() as u64)
                .map_err(DerivedError::from)
                .and_then(|total| {
                    *retained = total;
                    decode_record::<Claim>(bytes).map_err(DerivedError::from)
                }),
        );
        ControlFlow::Continue(())
    })?;
    let claim = result.ok_or(DerivedError::RowKeyMismatch {
        namespace: source.namespace,
    })??;
    index.require_claim(claim.id()).map_err(row_failure)?;
    Ok(claim)
}

/// Owner rows of every claim: each claim with the namespaces that hold it, read from every active family.
///
/// A row whose namespace routes to another family is refused.
pub(crate) fn read_owners(
    reader: &(impl StoreRead + ?Sized),
    families: &ActiveFamilies,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), BTreeMap<ClaimId, BTreeSet<NamespaceId>>>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = ScopedMemory::new(bounds);
    let mut owners: BTreeMap<ClaimId, BTreeSet<NamespaceId>> = BTreeMap::new();
    for tables in families {
        let visited =
            scan::visit_observed_index(reader, tables, None, &memory, |source, index| {
                owners
                    .entry(ClaimId::from_digest(*index.claim()))
                    .or_default()
                    .insert(source.namespace);
                Ok(())
            })?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(owners))
}

/// Visits the read observations of one namespace in ordinal order, one page of rows at a time.
///
/// The rows are the only record of the reads the namespace left in the store, so the visit refuses a row that is not
/// the ordinal of its position and a run of rows that is not as long as the `expected` count the header holds: the
/// reads it yields are complete or the visit fails.
///
/// # Errors
///
/// [`DerivedError::RowKeyMismatch`] and the decoding refusal of a row, [`DerivedError::IncompleteNamespace`] when
/// the rows are fewer or more than `expected`, the store errors, and the first error `visit` returns.
pub(crate) fn visit_observations(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    expected: u64,
    bounds: &ResourceBounds,
    mut visit: impl FnMut(ReadObservation) -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut seen: u64 = 0;
    let memory = ScopedMemory::new(bounds);
    // TODO: Inherit the enclosing cumulative byte/work/deadline checkpoint and result account.
    let ControlFlow::Continue(rows) =
        ObservedRows::read(reader, tables, namespace, &memory, &mut || Ok(()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    rows.visit_ordinals(reader, RowKind::Read, |observation| {
        seen = crate::derived::accounting::add(seen, 1)?;
        visit(observation)
    })?;
    if seen == expected {
        Ok(ControlFlow::Continue(()))
    } else {
        Err(DerivedError::IncompleteNamespace { namespace }.into())
    }
}

#[cfg(test)]
mod tests;
