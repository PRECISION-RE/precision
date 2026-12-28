use std::ops::ControlFlow;

use precision_project_format::encode_record;
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::super::accounting::{add, row_shape_bytes};
use super::super::storage::{CatalogRoot, FamilyDirectory, selected_generation};
use super::super::{DERIVED_CATALOG_KEY, DerivedError};
use super::physical::table_bytes;
use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::ScopedFamilyTables;
use crate::schema::{FamilyDescriptor, LAYOUT_SELECTOR_KEY};

/// `A`: the key and value bytes of the producing attestations of every family, the sealed ones included: sealing a
/// family moves no row out of the store.
///
/// # Errors
///
/// The store errors of the family reads and of the walks, and the checked arithmetic.
pub(crate) fn attestation_bytes(
    reader: &impl StoreRead,
    directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    let mut total: u64 = 0;
    for generation in directory.generations() {
        let ControlFlow::Continue(names) =
            ScopedFamilyTables::read_until(generation, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(bytes) =
            table_bytes(reader, names.tables().attestations()?, &[], checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        total = add(total, bytes)?;
    }
    Ok(ControlFlow::Continue(total))
}

/// The bytes of the layout rows the catalogue keeps beside the selected root: the family descriptors, the layout
/// selector, and the root rows of every other family.
///
/// # Errors
///
/// The store errors of the family reads and of the walks, and the checked arithmetic.
pub(crate) fn layout_bytes(
    reader: &impl StoreRead,
    directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError> {
    const PREFIX: &[u8; FamilyDescriptor::PREFIX.len()] =
        FamilyDescriptor::PREFIX.first_chunk().unwrap();
    let ControlFlow::Continue(mut total) = table_bytes(reader, STATE_TABLE, PREFIX, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut selector_bytes = 0;
    reader.visit(STATE_TABLE, LAYOUT_SELECTOR_KEY, &mut |key, value| {
        selector_bytes = row_shape_bytes(key, value.len());
        ControlFlow::Break(())
    })?;
    total = add(total, selector_bytes)?;
    let selected = selected_generation(reader)?;
    for generation in directory.generations() {
        if generation == selected {
            continue;
        }
        let ControlFlow::Continue(names) =
            ScopedFamilyTables::read_until(generation, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(bytes) =
            table_bytes(reader, names.tables().catalog()?, &[], checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        total = add(total, bytes)?;
    }
    Ok(ControlFlow::Continue(total))
}

/// The bytes the root row takes: its key and its encoding.
///
/// # Errors
///
/// The refusal to encode the root.
pub(crate) fn root_row_bytes(root: &CatalogRoot) -> Result<u64, DerivedError> {
    let encoded = encode_record(root)?;
    Ok(row_shape_bytes(DERIVED_CATALOG_KEY, encoded.len()))
}
