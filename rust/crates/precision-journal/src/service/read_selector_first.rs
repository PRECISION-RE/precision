use precision_claims::ReadSelector;

use crate::JournalError;

/// Finds the first occurrence of one selector under the original checkpoint.
pub(super) fn is_first(
    selectors: &[ReadSelector],
    index: usize,
    memory: &precision_resource_bounds::ScopedMemory<'_, precision_pass_host::PassContext>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<bool, JournalError> {
    checkpoint()?;
    let frame_bytes = size_of::<&ReadSelector>()
        + size_of::<
            precision_resource_bounds::MemoryReservation<'_, '_, precision_pass_host::PassContext>,
        >();
    let _frame = memory
        .reserve(frame_bytes as u64)
        .map_err(crate::DerivedError::from)?;
    let selected = selectors.get(index);
    for previous in selectors.iter().take(index) {
        checkpoint()?;
        if Some(previous) == selected {
            return Ok(false);
        }
    }
    Ok(true)
}
