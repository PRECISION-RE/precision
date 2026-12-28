use object::read::coff::{CoffFile, CoffHeader, Symbol};
use precision_pass_host::PassBudget;

use super::CoffFunctionDefinition;
use crate::{CoffReadError, CoffSymbolRecord};

pub(crate) fn read_definition<'data, Header: CoffHeader>(
    file: &CoffFile<'data, &'data [u8], Header>,
    original: CoffSymbolRecord<'data>,
    budget: &mut PassBudget<'_>,
) -> Result<Option<CoffFunctionDefinition<'data>>, CoffReadError> {
    budget.checkpoint()?;
    let table = file.coff_symbol_table();
    let symbol = crate::symbols::read_primary_symbol(file, original.index, budget)?;
    if symbol.section_number().0 <= 0 || !symbol.has_aux_function() {
        return Ok(None);
    }
    if symbol.number_of_aux_symbols() != 1 {
        return Err(CoffReadError::FunctionAuxiliaryCount {
            index: original.index,
            auxiliary: symbol.number_of_aux_symbols(),
        });
    }
    let auxiliary =
        table
            .aux_function(original.index)
            .map_err(|source| CoffReadError::FunctionAuxiliary {
                index: original.index,
                source,
            })?;
    budget.charge::<CoffFunctionDefinition<'data>>(0)?;
    Ok(Some(
        CoffFunctionDefinition::builder()
            .original(original)
            .auxiliary(auxiliary)
            .build(),
    ))
}
