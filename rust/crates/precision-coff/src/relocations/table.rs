use object::read::ReadRef;
use object::{LittleEndian, SectionIndex};
use precision_pass_host::PassBudget;

use super::CoffRelocationRecords;
use crate::{CoffMaterial, CoffReadError, CoffSectionBacking};

impl<'data> CoffMaterial<'data> {
    /// Exact raw section relocation table; short imports have no object relocations.
    ///
    /// # Errors
    /// Original section/table/overflow refusal or cumulative pass stop.
    pub fn relocations(
        &self,
        index: SectionIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffRelocationRecords<'_, 'data>>, CoffReadError> {
        let Some(section) = self.section(index, budget)? else {
            return Ok(None);
        };
        let header = section.header;
        let count = header.number_of_relocations.get(LittleEndian);
        let pointer = header.pointer_to_relocations.get(LittleEndian);
        let extended = header
            .characteristics
            .get(LittleEndian)
            .contains(object::pe::IMAGE_SCN_LNK_NRELOC_OVFL);
        if extended && count != u16::MAX {
            return Err(CoffReadError::RelocationOverflowHeader {
                section: index,
                count,
            });
        }
        if pointer == 0 && count != 0 {
            return Err(CoffReadError::RelocationPointer { section: index });
        }
        let overflow = if extended {
            let raw = self
                .bytes()
                .read_at::<object::pe::ImageRelocation>(u64::from(pointer))
                .map_err(|()| CoffReadError::RelocationOverflowBacking {
                    section: index,
                    offset: pointer,
                })?;
            let symbol = raw.symbol_table_index.get(LittleEndian);
            if symbol != 0 {
                return Err(CoffReadError::RelocationOverflowSymbol {
                    section: index,
                    symbol,
                });
            }
            let typ = raw.typ.get(LittleEndian);
            if typ != object::pe::IMAGE_REL_I386_ABSOLUTE {
                return Err(CoffReadError::RelocationOverflowType {
                    section: index,
                    typ,
                });
            }
            Some(raw)
        } else {
            None
        };
        let records = header.coff_relocations(self.bytes()).map_err(|source| {
            CoffReadError::RelocationTable {
                section: index,
                source,
            }
        })?;
        budget.charge::<CoffRelocationRecords<'_, 'data>>(0)?;
        Ok(Some(
            CoffRelocationRecords::builder()
                .section(index)
                .machine(self.machine())
                .maybe_section_bytes(match section.backing {
                    CoffSectionBacking::Backed { bytes, .. } => Some(bytes),
                    CoffSectionBacking::Unbacked { .. } => None,
                })
                .records(records)
                .maybe_overflow(overflow)
                .primary_symbols(&self.primary_symbols)
                .table_offset(pointer)
                .build(),
        ))
    }
}
