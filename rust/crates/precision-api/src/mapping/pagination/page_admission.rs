use connectrpc::ConnectError;
use precision_operations::NativeProducerError;
#[cfg(test)]
use precision_pass_host::{BudgetPayloadWriter, PassBudget};
#[cfg(test)]
use serde::Serialize;

use crate::ErrorCodes;

/// Admits a projected representation before copying it, beside its already retained source.
#[cfg(test)]
pub(crate) fn project<T: Serialize, W>(
    source: &T,
    budget: &mut PassBudget<'_>,
    convert: impl FnOnce(&T) -> W,
) -> Result<W, ConnectError> {
    budget.charge_storage::<W>(0).map_err(resource_failure)?;
    let mut writer = BudgetPayloadWriter::new(budget);
    let encoded = serde_json::to_writer(&mut writer, source);
    if let Some(cause) = writer.take_failure() {
        return Err(resource_failure(cause));
    }
    encoded.map_err(|source| {
        ConnectError::internal("listing projection cannot be admitted").with_source(source)
    })?;
    Ok(convert(source))
}

pub(crate) fn resource_failure(cause: precision_pass_host::PassStop) -> ConnectError {
    ErrorCodes::of(NativeProducerError::from(cause).into())
}
