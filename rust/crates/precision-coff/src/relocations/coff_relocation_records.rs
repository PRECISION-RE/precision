use bon::Builder;
use object::{LittleEndian, SectionIndex};
use precision_binary_model::FileOffset;
use precision_pass_host::PassBudget;

use super::symbol_index::relocation_symbol;
use super::{CoffRelocationField, CoffRelocationRecord};
use crate::CoffReadError;

/// Checked raw table cursor retaining an optional original overflow-count record.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffRelocationRecords<'material, 'data> {
    pub(super) section: SectionIndex,
    pub(super) machine: object::pe::Machine,
    pub(super) section_bytes: Option<&'data [u8]>,
    pub(super) records: &'data [object::pe::ImageRelocation],
    pub(super) overflow: Option<&'data object::pe::ImageRelocation>,
    pub(super) primary_symbols: &'material [bool],
    pub(super) table_offset: u32,
    #[builder(default)]
    pub(super) index: usize,
}

impl<'data> CoffRelocationRecords<'_, 'data> {
    /// Original overflow metadata, excluded from actual relocation iteration.
    pub const fn overflow_record(&self) -> Option<&'data object::pe::ImageRelocation> {
        self.overflow
    }

    /// Read one original record and verify its complete supported field and symbol domain.
    ///
    /// # Errors
    /// Absent/auxiliary target, incomplete known field, positional overflow or original pass refusal.
    pub fn next_record(
        &mut self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffRelocationRecord<'data>>, CoffReadError> {
        budget.checkpoint()?;
        let Some(raw) = self.records.get(self.index) else {
            return Ok(None);
        };
        let typ = raw.typ.get(LittleEndian);
        let offset = raw.virtual_address.get(LittleEndian);
        let no_write = self.machine == object::pe::IMAGE_FILE_MACHINE_I386
            && typ == object::pe::IMAGE_REL_I386_ABSOLUTE;
        if !no_write {
            let symbol = relocation_symbol(raw);
            match self.primary_symbols.get(symbol.0) {
                None => {
                    return Err(CoffReadError::RelocationSymbolAbsent {
                        section: self.section,
                        symbol,
                    });
                }
                Some(false) => {
                    return Err(CoffReadError::RelocationAuxiliaryTarget {
                        section: self.section,
                        symbol,
                    });
                }
                Some(true) => {}
            }
        }
        let field = if no_write {
            CoffRelocationField::NoWrite
        } else {
            let width = if self.machine == object::pe::IMAGE_FILE_MACHINE_I386 {
                match typ {
                    object::pe::IMAGE_REL_I386_SECTION => Some(size_of::<u16>()),
                    object::pe::IMAGE_REL_I386_DIR32
                    | object::pe::IMAGE_REL_I386_DIR32NB
                    | object::pe::IMAGE_REL_I386_REL32
                    | object::pe::IMAGE_REL_I386_SECREL => Some(size_of::<u32>()),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(width) = width {
                let bytes = usize::try_from(offset)
                    .ok()
                    .and_then(|start| {
                        start.checked_add(width).and_then(|end| {
                            self.section_bytes.and_then(|bytes| bytes.get(start..end))
                        })
                    })
                    .ok_or(CoffReadError::RelocationFieldBacking {
                        section: self.section,
                        offset,
                        width,
                    })?;
                let bits = if width == size_of::<u16>() {
                    bytes.try_into().ok().map(u16::from_le_bytes).map(u32::from)
                } else {
                    bytes.try_into().ok().map(u32::from_le_bytes)
                }
                .ok_or(CoffReadError::RelocationFieldBacking {
                    section: self.section,
                    offset,
                    width,
                })?;
                CoffRelocationField::Encoded { bytes, bits }
            } else {
                CoffRelocationField::Unsupported {
                    machine: self.machine,
                    typ,
                }
            }
        };
        let ordinal = self
            .index
            .checked_add(usize::from(self.overflow.is_some()))
            .ok_or(CoffReadError::RelocationOrdinalOverflow {
                section: self.section,
                index: self.index,
            })?;
        let position = ordinal
            .checked_mul(size_of::<object::pe::ImageRelocation>())
            .and_then(|offset| u64::try_from(offset).ok())
            .and_then(|offset| u64::from(self.table_offset).checked_add(offset))
            .ok_or(CoffReadError::RelocationOffsetOverflow {
                section: self.section,
                ordinal,
                offset: self.table_offset,
            })?;
        budget.charge::<CoffRelocationRecord<'data>>(0)?;
        let record = CoffRelocationRecord::builder()
            .section(self.section)
            .ordinal(ordinal)
            .file_offset(FileOffset::new(position))
            .raw(raw)
            .field(field)
            .build();
        self.index += 1;
        Ok(Some(record))
    }
}
