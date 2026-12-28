use precision_coff::{CoffMaterial, CoffSectionOffset, CoffSymbolDomain};
use precision_pass_host::PassBudget;

use super::{CoffDeclarationSource, CoffFunctionDeclaration};
use crate::CoffExtentError;

/// Every defined primary symbol of function type or with a function auxiliary record, in table order.
pub(crate) fn read_function_declarations(
    material: &CoffMaterial<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<CoffFunctionDeclaration>, CoffExtentError> {
    let Some(mut symbols) = material.symbols() else {
        return Ok(Vec::new());
    };
    let mut declarations = Vec::new();
    while let Some(symbol) = symbols.next_record(budget)? {
        let CoffSymbolDomain::Section(section) =
            CoffSymbolDomain::classify(symbol.section_number, symbol.value)
        else {
            continue;
        };
        let function_typed = (symbol.symbol_type.0 & object::pe::N_TMASK) >> object::pe::N_BTSHFT
            == object::pe::IMAGE_SYM_DTYPE_FUNCTION.0;
        if !function_typed
            && material
                .function_definition(symbol.index, budget)?
                .is_none()
        {
            continue;
        }
        declarations.push(CoffFunctionDeclaration {
            section,
            entry: CoffSectionOffset::new(symbol.value),
            symbol: Some(symbol.index),
            length: None,
            source: CoffDeclarationSource::Symbol,
        });
    }
    Ok(declarations)
}
