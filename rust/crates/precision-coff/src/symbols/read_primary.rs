use object::SymbolIndex;
use object::read::coff::{CoffFile, CoffHeader};
use precision_pass_host::PassBudget;

use crate::CoffReadError;

pub(crate) fn read_primary_symbol<'data, Header: CoffHeader>(
    file: &CoffFile<'data, &'data [u8], Header>,
    index: SymbolIndex,
    budget: &PassBudget<'_>,
) -> Result<&'data Header::Symbol, CoffReadError> {
    budget.checkpoint()?;
    file.coff_symbol_table()
        .symbol(index)
        .map_err(|source| CoffReadError::Symbol { index, source })
}
