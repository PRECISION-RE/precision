use precision_pass_host::PassBudget;

use super::ObjectFile;
use crate::{CoffReadError, CoffSymbolRecords};

pub(super) fn symbol_boundaries<'data>(
    file: &ObjectFile<'data>,
    bytes: &'data [u8],
    budget: &mut PassBudget<'_>,
) -> Result<Vec<bool>, CoffReadError> {
    let count = file.record_count();
    budget.charge_storage::<Vec<bool>>(count)?;
    let mut primary = vec![false; count];
    let mut records = CoffSymbolRecords::builder().file(file).bytes(bytes).build();
    while let Some(record) = records.next_record(budget)? {
        let slot = primary
            .get_mut(record.index.0)
            .ok_or(CoffReadError::SymbolSpanUnbacked {
                index: record.index,
            })?;
        *slot = true;
    }
    Ok(primary)
}
