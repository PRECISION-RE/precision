//! The namespaces without a trusted confirmed baseline: one record per namespace in the journal state table.
//!
//! A record is written when a namespace leaves the active catalogue with its history (a sealed family withdraws its
//! route, a store layout lift discards the derived representation). It stays until an attributed confirmation
//! establishes a new baseline. Its bytes are counted in the catalogue accounting with the other control records.

use std::ops::{Bound, ControlFlow};

use precision_claims::NamespaceId;
use precision_store::{StoreRead, StoreWriter, TableName};

use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::LEGACY_DERIVED_NAMESPACES_TABLE;
use crate::derived::accounting::{add, row_bytes};
use crate::derived::storage::editions::namespace_of_source_key;
use crate::derived::storage::{keys, traversal};
use crate::schema::{BaselineLoss, BaselineLossCause, FamilyRole, family_tables};

/// The state key of the baseline loss record of `namespace`.
fn loss_key(namespace: NamespaceId) -> Vec<u8> {
    BaselineLoss::key(&keys::namespace_key(namespace))
}

/// Whether `namespace` has no trusted confirmed baseline.
///
/// # Errors
///
/// [`JournalError::BaselineLossRefused`] for a record that does not decode, and the store error of the read.
pub(crate) fn baseline_is_lost(
    reader: &(impl StoreRead + ?Sized),
    namespace: NamespaceId,
) -> Result<bool, JournalError> {
    let Some(bytes) = reader.get(STATE_TABLE, &loss_key(namespace))? else {
        return Ok(false);
    };
    BaselineLoss::decode(&bytes).map_err(|source| JournalError::BaselineLossRefused { source })?;
    Ok(true)
}

/// Exact original baseline-loss row bytes for a proposed attributed recovery.
pub(crate) fn baseline_loss_row_bytes(
    reader: &impl StoreRead,
    namespace: NamespaceId,
) -> Result<Option<u64>, JournalError> {
    let mut result = None;
    reader.visit(STATE_TABLE, &loss_key(namespace), &mut |key, value| {
        result = Some(
            BaselineLoss::decode(value)
                .map(|_| row_bytes(key, value))
                .map_err(|source| JournalError::BaselineLossRefused { source }),
        );
        std::ops::ControlFlow::Continue(())
    })?;
    result.transpose()
}

/// Records that `namespace` has no trusted confirmed baseline, and returns the bytes the record adds.
///
/// A record that already exists is kept as it is and adds no bytes: the first loss stays the recorded cause.
///
/// # Errors
///
/// The store errors of the read and the write.
pub(crate) fn record_baseline_loss(
    writer: &mut impl StoreWriter,
    namespace: NamespaceId,
    cause: BaselineLossCause,
) -> Result<u64, JournalError> {
    let key = loss_key(namespace);
    if writer.get(STATE_TABLE, &key)?.is_some() {
        return Ok(0);
    }
    let record = BaselineLoss::of(cause).encode();
    writer.put(STATE_TABLE, &key, &record)?;
    Ok(row_bytes(&key, &record))
}

/// Removes the baseline loss record of `namespace`, and returns the bytes the record held.
///
/// # Errors
///
/// The store errors of the read and the delete.
pub(crate) fn remove_baseline_loss(
    writer: &mut impl StoreWriter,
    namespace: NamespaceId,
) -> Result<u64, JournalError> {
    let key = loss_key(namespace);
    let Some(record) = writer.get(STATE_TABLE, &key)? else {
        return Ok(0);
    };
    writer.delete(STATE_TABLE, &key)?;
    Ok(row_bytes(&key, &record))
}

/// What recording the baselines of a discarded derived representation found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscardedBaselines {
    /// Control or production metadata rows whose key names a namespace.
    ///
    /// A namespace can have controls and multiple retained productions in several family generations.
    pub attributed_headers: u64,
    /// Namespaces whose baseline this lift made unavailable: the distinct namespaces the metadata rows name whose loss
    /// no earlier record already held, since the first loss stays the recorded cause.
    pub namespaces: u64,
    /// Metadata rows whose key identifies neither a control nor a complete production.
    pub unattributable_headers: u64,
}

/// Records the baseline loss of every namespace that has a header row in any namespaces table of the store, legacy
/// or of any family generation, before the derived representation is discarded.
///
/// The key of a header row names its namespace whatever its value holds, so a header that no build can decode still
/// records the loss of its namespace.
///
/// # Errors
///
/// The store errors of the metadata visit, the scans and the writes.
pub(crate) fn record_discarded_baselines(
    writer: &mut impl StoreWriter,
) -> Result<DiscardedBaselines, JournalError> {
    let mut tables = vec![LEGACY_DERIVED_NAMESPACES_TABLE.as_str().to_owned()];
    tables.extend(
        family_tables(&*writer)?
            .into_iter()
            .filter(|(_, role, _)| *role == FamilyRole::Namespaces)
            .map(|(name, _, _)| name),
    );
    let mut found = DiscardedBaselines::default();
    for name in tables {
        let table = TableName::new(&name)?;
        let mut failure = None;
        writer.visit_range(table, Bound::Unbounded, Bound::Unbounded, &mut |key, _| {
            let counted = if namespace_of_source_key(key).is_ok() {
                add(found.attributed_headers, 1).map(|value| found.attributed_headers = value)
            } else {
                add(found.unattributable_headers, 1)
                    .map(|value| found.unattributable_headers = value)
            };
            match counted {
                Ok(()) => ControlFlow::Continue(()),
                Err(cause) => {
                    failure = Some(cause);
                    ControlFlow::Break(())
                }
            }
        })?;
        if let Some(cause) = failure {
            return Err(cause.into());
        }
        let mut start = None;
        loop {
            let mut next = None;
            writer.visit_range(
                table,
                start.as_deref().map_or(Bound::Unbounded, Bound::Included),
                Bound::Unbounded,
                &mut |key, _| match namespace_of_source_key(key) {
                    Ok(namespace) => {
                        next = Some(namespace);
                        ControlFlow::Break(())
                    }
                    Err(_) => ControlFlow::Continue(()),
                },
            )?;
            let Some(namespace) = next else {
                break;
            };
            if record_baseline_loss(writer, namespace, BaselineLossCause::StoreLayoutLift)? > 0 {
                found.namespaces = add(found.namespaces, 1)?;
            }
            start = keys::prefix_end(namespace.identity().digest());
            if start.is_none() {
                break;
            }
        }
    }
    Ok(found)
}

/// The bytes every baseline loss record holds in the catalogue accounting, after each record is checked to decode.
///
/// # Errors
///
/// [`JournalError::BaselineLossRefused`] for the first record that does not decode, and the store error of the scan.
pub(crate) fn baseline_loss_bytes(reader: &(impl StoreRead + ?Sized)) -> Result<u64, JournalError> {
    baseline_loss_bytes_until(reader, &mut || {
        Ok(ControlFlow::<std::convert::Infallible>::Continue(()))
    })
    .map(traversal::complete)
}

/// Counts validated loss records in the borrowed physical census.
pub(crate) fn baseline_loss_bytes_until<Stopped>(
    reader: &(impl StoreRead + ?Sized),
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<Stopped, u64>, JournalError> {
    const PREFIX: &[u8; BaselineLoss::PREFIX.len()] = BaselineLoss::PREFIX.first_chunk().unwrap();
    let mut total: u64 = 0;
    let walked = traversal::visit_borrowed_prefix(reader, STATE_TABLE, PREFIX, |key, value| {
        let checked = checkpoint()?;
        if checked.is_break() {
            return Ok(checked);
        }
        BaselineLoss::decode(value)
            .map_err(|source| JournalError::BaselineLossRefused { source })?;
        total = add(total, row_bytes(key, value))?;
        Ok(ControlFlow::Continue(()))
    })?;
    Ok(walked.map_continue(|()| total))
}

#[cfg(test)]
mod tests;
