use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassStop};

use super::constants::{PUSH_IMMEDIATE_BYTES, PUSH_IMMEDIATE_OPCODE};
use crate::reader::ImageReader;

/// The addresses of `records` that the file-backed executable bytes of the image push.
///
/// Instruction boundaries are not established here: the five bytes of a `push imm32` count wherever they lie.
///
/// # Errors
/// A spent pass deadline or resource bound.
pub(super) fn pushed_records<Record>(
    reader: &ImageReader<'_>,
    records: &BTreeMap<VirtualAddress, Record>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    let mut pushed = BTreeSet::new();
    if records.is_empty() {
        return Ok(pushed);
    }
    for section in reader
        .image
        .sections()
        .iter()
        .filter(|section| section.permissions().executable())
    {
        let code = reader.image.section_bytes(reader.bytes, section);
        for instruction in code.windows(PUSH_IMMEDIATE_BYTES) {
            let [PUSH_IMMEDIATE_OPCODE, address @ ..] = instruction else {
                continue;
            };
            budget.checkpoint()?;
            let Ok(address) = address.try_into().map(u32::from_le_bytes) else {
                continue;
            };
            let address = VirtualAddress::new(u64::from(address));
            if records.contains_key(&address) && !pushed.contains(&address) {
                budget.charge_storage::<VirtualAddress>(0)?;
                pushed.insert(address);
            }
        }
    }
    Ok(pushed)
}
