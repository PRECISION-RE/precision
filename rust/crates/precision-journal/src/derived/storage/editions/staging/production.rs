use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreWriter;
use precision_wire_model::WireValue;
use std::ops::ControlFlow;

use super::super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::record::stage_record;
use super::record_id::ImmutableRecordId;
use super::row::ImmutableRow;
use super::value::ImmutableValue;
use super::{ImmutableStageError, ReservedEditionWrite};
use crate::derived::FamilyTables;
use crate::{DerivedError, JournalError};

/// Stages the exact producing envelope through the shared immutable row owner.
pub(in crate::derived::storage::editions) fn stage_production<'memory, 'resources, A>(
    writer: &mut impl StoreWriter,
    tables: &FamilyTables,
    location: EditionLocation,
    value: &impl WireValue,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedEditionWrite<'memory, 'resources, A>>, ImmutableStageError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let key_reservation = memory.reserve(EDITION_KEY_BYTES as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _key = key_reservation
        .map_err(Into::<DerivedError>::into)
        .map_err(JournalError::from)?;
    let key = location.key();
    stage_record(
        writer,
        tables,
        &ImmutableRow {
            location,
            record: ImmutableRecordId::Production,
            key: &key,
            value: ImmutableValue::Record(value),
        },
        memory,
        checkpoint,
    )
}
