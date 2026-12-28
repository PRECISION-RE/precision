use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;

use super::error::RecipeProjectionError;
use super::production::NamespaceProduction;
use super::resolve::read_production_facts;
use crate::derived::FamilyTables;
use crate::derived::storage::{hash_stored_bytes, stored_row::row_failure};
use crate::{DerivedError, JournalError, NamespaceSource, RecipeSource};

/// Borrows only the actual observed recipe whose logical control permits current support.
pub(in crate::derived::storage) fn visit_observed_current_recipe(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    namespace: NamespaceId,
    memory: &ScopedMemory<'_, precision_pass_host::PassContext>,
    visit: &mut impl FnMut(&RecipeSource<'_, '_, '_>) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let context = memory.admission();
    let checkpoint = || {
        context
            .checkpoint()
            .map_err(DerivedError::from)
            .map_err(JournalError::from)
    };
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(source) =
        read_production_facts(reader, tables, namespace, NamespaceSource::Observed, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let source = source.ok_or(DerivedError::RouteWithoutHeader { namespace })?;
    if !source.current() {
        return Ok(ControlFlow::Continue(()));
    }
    let workspace = memory.reserve(
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<super::location::EditionLocation>(),
                size_of::<[u8; super::location::EDITION_KEY_BYTES]>(),
                size_of::<std::ops::Range<usize>>(),
                size_of::<Option<Result<ControlFlow<()>, JournalError>>>(),
                size_of_val(visit),
            ],
        )
        .map_err(DerivedError::from)?,
    );
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _workspace = workspace.map_err(DerivedError::from)?;
    let location = source.location;
    let range = source.recipe.clone();
    drop(source);
    let mut consumed = None;
    let visited = reader.visit(tables.namespaces()?, &location.key(), &mut |key, bytes| {
        consumed = Some((|| {
            location.require_key(key).map_err(row_failure)?;
            let ControlFlow::Continue(identity) = hash_stored_bytes(bytes, memory, |_| {
                crate::derived::checked_checkpoint(&mut || checkpoint())
            })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            NamespaceProduction::require_identity(identity, location.edition)?;
            let recipe = bytes.get(range.clone()).ok_or_else(|| {
                row_failure(RecipeProjectionError {
                    start: range.start,
                    end: range.end,
                    length: bytes.len(),
                })
            })?;
            RecipeSource::with_verified(recipe, memory, visit)
        })());
        ControlFlow::Break(())
    });
    let outcome = if let Some(outcome) = consumed {
        outcome?
    } else {
        visited?;
        return Err(DerivedError::RouteWithoutHeader { namespace }.into());
    };
    if outcome.is_break() || crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    Ok(ControlFlow::Continue(()))
}

#[cfg(test)]
mod tests;
