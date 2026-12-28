use precision_binary_model::StageAddress;

use super::FunctionBodyError;

/// Admits an entry covered by at least one validated body range.
///
/// # Errors
/// Uncovered or cross-stage entry.
pub(crate) fn validate_entry_coverage(
    entry: StageAddress,
    covered: bool,
) -> Result<(), FunctionBodyError> {
    if covered {
        Ok(())
    } else {
        Err(FunctionBodyError::EntryOutside { entry })
    }
}
