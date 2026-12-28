//! The layout selector: the store-level pointer to the family generation that new allocations target.

use std::ops::ControlFlow;

use precision_store::StoreRead;

use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::FamilyTables;
use crate::schema::{FamilyGeneration, LAYOUT_SELECTOR_KEY, LayoutDirectoryError, LayoutSelector};

/// The generation the layout selector names: the one new namespaces and the catalogue root are routed to.
///
/// # Errors
///
/// [`JournalError::LayoutSelectorRefused`] for a missing or undecodable selector.
pub(crate) fn selected_generation(
    reader: &(impl StoreRead + ?Sized),
) -> Result<FamilyGeneration, JournalError> {
    let mut selected = None;
    let read = reader.visit(STATE_TABLE, LAYOUT_SELECTOR_KEY, &mut |_, bytes| {
        selected = Some(LayoutSelector::decode(bytes).map(LayoutSelector::generation));
        ControlFlow::Break(())
    });
    if let Some(Err(source)) = selected {
        return Err(JournalError::LayoutSelectorRefused { source });
    }
    read?;
    selected
        .unwrap_or(Err(LayoutDirectoryError::Empty))
        .map_err(|source| JournalError::LayoutSelectorRefused { source })
}

/// The tables of the selected generation: where the catalogue root lives.
///
/// # Errors
///
/// The refusals of [`selected_generation`].
pub(crate) fn selected_tables(
    reader: &(impl StoreRead + ?Sized),
) -> Result<FamilyTables, JournalError> {
    selected_generation(reader).map(FamilyTables::of)
}
