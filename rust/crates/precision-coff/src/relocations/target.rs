use object::pe::ImageSectionHeader;
use object::{LittleEndian, SectionIndex};
use precision_pass_host::PassBudget;

use super::symbol_index::relocation_symbol;
use super::{
    CoffRelocationField, CoffRelocationRecord, CoffRelocationTarget, CoffRelocationTargetError,
};
use crate::{CoffMaterial, CoffReadError, CoffSectionOffset, CoffSymbolDomain};

impl<'data> CoffMaterial<'data> {
    /// Evaluated destination of one original relocation of this object.
    ///
    /// The primary symbol is the only source of a destination; the stored field supplies the addend.
    ///
    /// # Errors
    /// Short import material, or a primary domain that is not a section.
    /// Also a nonzero header address of the field or destination section, or an object or pass refusal.
    pub fn relocation_target(
        &self,
        record: &CoffRelocationRecord<'data>,
        budget: &mut PassBudget<'_>,
    ) -> Result<CoffRelocationTarget, CoffRelocationTargetError> {
        budget.checkpoint().map_err(CoffReadError::from)?;
        let (typ, bits) = match record.field {
            CoffRelocationField::NoWrite => return Ok(CoffRelocationTarget::NoWrite),
            CoffRelocationField::Unsupported { machine, typ } => {
                return Ok(CoffRelocationTarget::Unsupported { machine, typ });
            }
            CoffRelocationField::Encoded { bits, .. } => (record.raw.typ.get(LittleEndian), bits),
        };
        let symbol_index = relocation_symbol(record.raw);
        let field_section = self.section(record.section, budget)?.ok_or(
            CoffRelocationTargetError::ImportMaterial {
                symbol: symbol_index,
            },
        )?;
        refuse_nonzero_address(record.section, field_section.header)?;
        let symbol = self.symbol(symbol_index, budget)?.ok_or(
            CoffRelocationTargetError::ImportMaterial {
                symbol: symbol_index,
            },
        )?;
        let section = match CoffSymbolDomain::classify(symbol.section_number, symbol.value) {
            CoffSymbolDomain::Section(section) => section,
            CoffSymbolDomain::Undefined => {
                return Err(CoffRelocationTargetError::UndefinedSymbol {
                    symbol: symbol.index,
                });
            }
            CoffSymbolDomain::Common(size) => {
                return Err(CoffRelocationTargetError::CommonSymbol {
                    symbol: symbol.index,
                    size,
                });
            }
            CoffSymbolDomain::Absolute => {
                return Err(CoffRelocationTargetError::AbsoluteSymbol {
                    symbol: symbol.index,
                });
            }
            CoffSymbolDomain::Debug => {
                return Err(CoffRelocationTargetError::DebugSymbol {
                    symbol: symbol.index,
                });
            }
            CoffSymbolDomain::Invalid(section) => {
                return Err(CoffRelocationTargetError::InvalidSymbolSection {
                    symbol: symbol.index,
                    section,
                });
            }
        };
        let target_section =
            self.section(section, budget)?
                .ok_or(CoffRelocationTargetError::ImportMaterial {
                    symbol: symbol_index,
                })?;
        refuse_nonzero_address(section, target_section.header)?;
        Ok(match typ {
            object::pe::IMAGE_REL_I386_SECTION if bits == 0 => {
                CoffRelocationTarget::SectionNumber { section }
            }
            object::pe::IMAGE_REL_I386_SECTION => CoffRelocationTarget::SectionNumberWithField {
                section,
                field: bits,
            },
            object::pe::IMAGE_REL_I386_DIR32
            | object::pe::IMAGE_REL_I386_DIR32NB
            | object::pe::IMAGE_REL_I386_REL32
            | object::pe::IMAGE_REL_I386_SECREL => CoffRelocationTarget::SectionOffset {
                section,
                offset: CoffSectionOffset::new(symbol.value.wrapping_add(bits)),
            },
            _ => CoffRelocationTarget::Unsupported {
                machine: self.machine(),
                typ,
            },
        })
    }
}

/// Refuses a section whose header holds a nonzero address, which the section-offset model does not admit.
fn refuse_nonzero_address(
    section: SectionIndex,
    header: &ImageSectionHeader,
) -> Result<(), CoffRelocationTargetError> {
    let address = header.virtual_address.get(LittleEndian);
    if address == 0 {
        Ok(())
    } else {
        Err(CoffRelocationTargetError::NonzeroSectionAddress { section, address })
    }
}
