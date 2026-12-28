use std::collections::BTreeMap;

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSymbolDomain};
use precision_pass_host::PassBudget;

use crate::CoffExtentError;

/// Sections whose COMDAT selection is associative to each target section, keyed by the target index.
pub(crate) type Associations = BTreeMap<usize, Vec<SectionIndex>>;

/// The associative sections of one object, each keyed by the section it is associated with.
pub(crate) fn read_associations(
    material: &CoffMaterial<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Associations, CoffExtentError> {
    let mut associations = Associations::new();
    let Some(mut symbols) = material.symbols() else {
        return Ok(associations);
    };
    while let Some(symbol) = symbols.next_record(budget)? {
        let CoffSymbolDomain::Section(section) =
            CoffSymbolDomain::classify(symbol.section_number, symbol.value)
        else {
            continue;
        };
        let Some(definition) = material.section_definition(symbol.index, budget)? else {
            continue;
        };
        if let Some(target) = definition.association() {
            associations.entry(target.get()).or_default().push(section);
        }
    }
    Ok(associations)
}
