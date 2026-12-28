use precision_binary_model::FileOffset;
use precision_codeview::{CodeViewScopeIndex, CodeViewSymbol, CodeViewSymbols};
use precision_coff::CoffMaterial;
use precision_pass_host::PassBudget;

use super::{CodeViewCoffProcedure, CodeViewCoffProcedureOutcome, CodeViewCoffStream};
use crate::{
    CodeViewCoffReadError,
    location::{RelocationIndex, resolve},
};

pub(super) fn read_stream<'data>(
    mut cursor: CodeViewSymbols<'data>,
    material: &CoffMaterial<'data>,
    origin: FileOffset,
    index: &RelocationIndex<'data>,
    budget: &mut PassBudget<'_>,
) -> Result<CodeViewCoffStream<'data>, CodeViewCoffReadError> {
    let mut records = Vec::new();
    while let Some(record) = cursor.next_symbol(budget)? {
        budget.charge_storage::<CodeViewSymbol<'data>>(0)?;
        records.push(record);
    }
    let scopes = CodeViewScopeIndex::parse(&records, budget)?;
    let mut procedures = Vec::new();
    for &symbol in &records {
        let procedure_outcome = match symbol.procedure(budget) {
            Ok(None) => continue,
            Ok(Some(original)) => {
                let location = match resolve(material, &original, origin, index, budget) {
                    Err(error) if error.is_stop() => return Err(error),
                    resolved => resolved,
                };
                budget.charge::<CodeViewCoffProcedure<'data>>(0)?;
                Ok(CodeViewCoffProcedure::builder()
                    .original(original)
                    .location(location)
                    .build())
            }
            Err(error) => {
                let error = CodeViewCoffReadError::from(error);
                if error.is_stop() {
                    return Err(error);
                }
                Err(error)
            }
        };
        budget.charge::<CodeViewCoffProcedureOutcome<'data>>(0)?;
        procedures.push(
            CodeViewCoffProcedureOutcome::builder()
                .symbol(symbol)
                .procedure(procedure_outcome)
                .build(),
        );
    }
    budget.charge::<CodeViewCoffStream<'data>>(0)?;
    Ok(CodeViewCoffStream::builder()
        .records(records)
        .scopes(scopes)
        .procedures(procedures)
        .build())
}
