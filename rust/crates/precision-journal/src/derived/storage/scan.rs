//! Walks of the observed secondary indexes, with bounded pages of keys and no value copies.

use precision_resource_bounds::{ResourceBounds, ScopedMemory};
use precision_store::StoreRead;
use std::ops::ControlFlow;

use super::editions::index_key::{EditionIndexKey, EditionIndexKeyError};
use super::editions::location::EditionLocation;
use super::generation::{RowRoute, require_routed_to};
use super::stored_row::row_failure;
use super::{keys, traversal};
use crate::JournalError;
use crate::derived::FamilyTables;

/// Visits the owners of all claims or the claims of a single encoded element.
/// The page releases its backend guard before the route and claim lookups.
pub(super) fn visit_observed_index(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    element: Option<&[u8]>,
    memory: &ScopedMemory<'_, ResourceBounds>,
    mut visit: impl FnMut(EditionLocation, EditionIndexKey<'_>) -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    let (table, prefix) = match element {
        Some(element) => (tables.elements()?, keys::element_prefix(element)),
        None => (tables.owners()?, Vec::new()),
    };
    let end = keys::prefix_end(&prefix);
    traversal::visit_shapes_until(reader, table, &prefix, end.as_deref(), |key, length| {
        let (source, index) = match element {
            Some(element) => {
                let (source, index, actual) =
                    EditionIndexKey::read_element(key).map_err(row_failure)?;
                if actual != element {
                    return Err(row_failure(EditionIndexKeyError::Element).into());
                }
                (source, index)
            }
            None => EditionIndexKey::read_owner(key).map_err(row_failure)?,
        };
        if length != 0 {
            return Err(row_failure(EditionIndexKeyError::NonemptyValue { actual: length }).into());
        }
        if require_routed_to(reader, source.namespace, tables)? == RowRoute::Fenced {
            return Ok(ControlFlow::Continue(()));
        }
        let ControlFlow::Continue(observed) =
            super::editions::index_is_observed(reader, tables, source, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if observed {
            visit(source, index)?;
        }
        Ok(ControlFlow::Continue(()))
    })
}
