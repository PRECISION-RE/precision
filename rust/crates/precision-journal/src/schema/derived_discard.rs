use std::ops::{Bound, ControlFlow};

use precision_store::{StoreRead, StoreWriter, TableName, VisitOutcome};

use super::family_name::FamilyRole;
use super::layout_content::derived_tables;
use super::layout_control::LAYOUT_CONTROL_KEY;
use super::layout_directory::{FamilyDescriptor, LAYOUT_SELECTOR_KEY, NAMESPACE_ROUTE_PREFIX};
use super::namespace_fence::NamespaceFence;
use crate::JournalError;
use crate::constants::{
    CACHE_RESULTS_TABLE, CACHE_SCAN_PAGE_SIZE, CACHE_STAMPS_TABLE, STATE_TABLE,
};
use crate::derived::{DERIVED_INITIALIZED_KEY, TRAVERSAL_PAGE_BYTES, prefix_end};

/// Cache table of the snapshot generation of each payload, retired with the witness-keyed stamp.
const LEGACY_CACHE_GENERATIONS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-cache-generations");
/// Cache table of the complete view stamp of each payload, retired with the witness-keyed stamp.
const LEGACY_CACHE_REVISIONS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-cache-revisions");

/// Derived rows removed by a store upgrade, per table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DerivedDiscard {
    /// Rows of the static cache results table.
    pub cache_results: usize,
    /// Rows of the cache stamp table.
    pub cache_stamps: usize,
    /// Rows of the retired cache generation and revision tables.
    pub legacy_cache_stamps: usize,
    /// Rows of the derived catalog table.
    pub catalog: usize,
    /// Rows of the derived namespace header table.
    pub namespaces: usize,
    /// Rows of the derived item table.
    pub items: usize,
    /// Rows of the derived claim owner table.
    pub owners: usize,
    /// Rows of the derived element index table.
    pub elements: usize,
    /// Rows of producing resource attestations.
    pub attestations: usize,
    /// Namespace routes, which are derived state and are discarded with the catalogue they route.
    pub namespace_routes: usize,
    /// Whether the derived initialization marker was set.
    pub initialized_marker: bool,
}

impl DerivedDiscard {
    /// Removes every derived row and the initialization marker inside the writer's transaction.
    ///
    /// # Errors
    ///
    /// The store error of a scan or a delete; the transaction is then not committed.
    pub fn purge(writer: &mut impl StoreWriter) -> Result<Self, JournalError> {
        let mut discard = Self {
            cache_results: discard_table(writer, CACHE_RESULTS_TABLE)?,
            cache_stamps: discard_table(writer, CACHE_STAMPS_TABLE)?,
            legacy_cache_stamps: discard_table(writer, LEGACY_CACHE_GENERATIONS_TABLE)?
                + discard_table(writer, LEGACY_CACHE_REVISIONS_TABLE)?,
            catalog: 0,
            namespaces: 0,
            items: 0,
            owners: 0,
            elements: 0,
            attestations: 0,
            namespace_routes: discard_prefix(writer, STATE_TABLE, NAMESPACE_ROUTE_PREFIX)?,
            initialized_marker: discard_state_key(writer, DERIVED_INITIALIZED_KEY)?,
        };
        // Every table the derived grammar names is derived state of the representation and is dropped with its rows:
        // the legacy names, the family names of every generation, sealed ones included, and the reserved names.
        for (name, role) in derived_tables(&*writer)? {
            let table = TableName::new(&name)?;
            let rows = count_rows(&*writer, table)?;
            writer.drop_table(table)?;
            let total = match role {
                FamilyRole::Catalog => &mut discard.catalog,
                FamilyRole::Namespaces => &mut discard.namespaces,
                FamilyRole::Items => &mut discard.items,
                FamilyRole::Owners => &mut discard.owners,
                FamilyRole::Elements => &mut discard.elements,
                FamilyRole::Attestations => &mut discard.attestations,
            };
            *total += rows;
        }
        Ok(discard)
    }

    /// Removes the layout control, the layout selector, every family descriptor and namespace fence, the records that admit the
    /// derived tables the purge removed, and returns how many were removed.
    ///
    /// # Errors
    ///
    /// The store error of a read, a scan or a delete; the transaction is then not committed.
    pub fn discard_layout_records(writer: &mut impl StoreWriter) -> Result<usize, JournalError> {
        let mut discarded = discard_prefix(writer, STATE_TABLE, FamilyDescriptor::PREFIX)?;
        discarded += discard_prefix(writer, STATE_TABLE, NamespaceFence::PREFIX)?;
        for key in [LAYOUT_CONTROL_KEY, LAYOUT_SELECTOR_KEY] {
            discarded += usize::from(discard_state_key(writer, key)?);
        }
        Ok(discarded)
    }

    /// Rows removed from the derived tables.
    #[must_use]
    pub const fn rows(&self) -> usize {
        self.cache_results
            + self.cache_stamps
            + self.legacy_cache_stamps
            + self.catalog
            + self.namespaces
            + self.items
            + self.owners
            + self.elements
            + self.attestations
            + self.namespace_routes
    }
}

/// A family is dropped as a whole. Nothing in its keys or values needs to survive the visit.
fn count_rows(reader: &impl StoreRead, table: TableName<'_>) -> Result<usize, JournalError> {
    let mut counted = 0;
    reader.visit_range(table, Bound::Unbounded, Bound::Unbounded, &mut |_, _| {
        counted += 1;
        ControlFlow::Continue(())
    })?;
    Ok(counted)
}

fn discard_table(
    writer: &mut impl StoreWriter,
    table: TableName<'_>,
) -> Result<usize, JournalError> {
    discard_prefix(writer, table, &[])
}

/// The writer cannot delete during a visit. Keep one page of keys until the guard is released.
/// A key larger than the page travels alone, so every nonempty page advances.
fn discard_prefix(
    writer: &mut impl StoreWriter,
    table: TableName<'_>,
    prefix: &[u8],
) -> Result<usize, JournalError> {
    let end = prefix_end(prefix);
    let mut discarded = 0;
    let mut keys = Vec::new();
    loop {
        let mut bytes = 0;
        let outcome = writer.visit_range(
            table,
            Bound::Included(prefix),
            end.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
            &mut |key, _| {
                let cost = size_of::<Vec<u8>>().saturating_add(key.len());
                if !keys.is_empty()
                    && (keys.len() >= CACHE_SCAN_PAGE_SIZE
                        || cost > TRAVERSAL_PAGE_BYTES.saturating_sub(bytes))
                {
                    return ControlFlow::Break(());
                }
                keys.push(key.to_vec());
                bytes += cost;
                ControlFlow::Continue(())
            },
        )?;
        for key in keys.drain(..) {
            writer.delete(table, &key)?;
            discarded += 1;
        }
        if outcome != VisitOutcome::Stopped {
            return Ok(discarded);
        }
    }
}

fn discard_state_key(writer: &mut impl StoreWriter, key: &[u8]) -> Result<bool, JournalError> {
    let present = writer.visit(STATE_TABLE, key, &mut |_, _| ControlFlow::Continue(()))?
        != VisitOutcome::Absent;
    if present {
        writer.delete(STATE_TABLE, key)?;
    }
    Ok(present)
}
