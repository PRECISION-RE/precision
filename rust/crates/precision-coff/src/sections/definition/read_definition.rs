use object::LittleEndian;
use object::read::coff::{CoffFile, CoffHeader, Symbol};
use precision_pass_host::PassBudget;

use super::CoffSectionDefinition;
use crate::{CoffReadError, CoffSectionIndex, CoffSymbolRecord};

pub(crate) fn read_section_definition<'data, Header: CoffHeader>(
    file: &CoffFile<'data, &'data [u8], Header>,
    original: CoffSymbolRecord<'data>,
    budget: &mut PassBudget<'_>,
) -> Result<Option<CoffSectionDefinition<'data>>, CoffReadError> {
    let symbol = crate::symbols::read_primary_symbol(file, original.index, budget)?;
    if symbol.section_number().0 <= 0 || !symbol.has_aux_section() {
        return Ok(None);
    }
    if symbol.number_of_aux_symbols() != 1 {
        return Err(CoffReadError::SectionAuxiliaryCount {
            index: original.index,
            auxiliary: symbol.number_of_aux_symbols(),
        });
    }
    let auxiliary = file
        .coff_symbol_table()
        .aux_section(original.index)
        .map_err(|source| CoffReadError::SectionAuxiliary {
            index: original.index,
            source,
        })?;
    let association = if auxiliary.selection == object::pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE {
        let low = u32::from(auxiliary.number.get(LittleEndian));
        let number = if Header::is_type_bigobj() {
            low | (u32::from(auxiliary.high_number.get(LittleEndian)) << u16::BITS)
        } else {
            low
        };
        Some(CoffSectionIndex::new(usize::try_from(number).map_err(
            |_| CoffReadError::SectionAssociationDomain {
                index: original.index,
                number,
            },
        )?))
    } else {
        None
    };
    budget.charge::<CoffSectionDefinition<'data>>(0)?;
    Ok(Some(
        CoffSectionDefinition::builder()
            .original(original)
            .auxiliary(auxiliary)
            .maybe_association(association)
            .build(),
    ))
}
