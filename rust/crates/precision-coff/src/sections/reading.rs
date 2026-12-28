use object::read::coff::{CoffFile, CoffHeader};
use object::{LittleEndian, SectionIndex};
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassBudget;

use super::{CoffSection, CoffSectionBacking};
use crate::material::{MaterialKind, ObjectFile};
use crate::{CoffMaterial, CoffReadError};

impl<'data> CoffMaterial<'data> {
    /// Read exact original section backing; short imports have no object sections.
    ///
    /// # Errors
    /// Invalid section/name/backing or original pass refusal.
    pub fn section(
        &self,
        index: SectionIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffSection<'data>>, CoffReadError> {
        budget.checkpoint()?;
        match &self.kind {
            MaterialKind::Object(ObjectFile::Ordinary(file)) => {
                read_section(file, self.bytes(), index, budget).map(Some)
            }
            MaterialKind::Object(ObjectFile::Big(file)) => {
                read_section(file, self.bytes(), index, budget).map(Some)
            }
            MaterialKind::Import { .. } => Ok(None),
        }
    }
}

fn read_section<'data, Header: CoffHeader>(
    file: &CoffFile<'data, &'data [u8], Header>,
    bytes: &'data [u8],
    index: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<CoffSection<'data>, CoffReadError> {
    let header = file
        .coff_section_table()
        .section(index)
        .map_err(|_| CoffReadError::SectionIndex { section: index })?;
    if let Some(offset) = header
        .name_offset()
        .map_err(|source| CoffReadError::SectionName {
            section: index,
            source,
        })?
        && usize::try_from(offset)
            .ok()
            .is_none_or(|offset| offset < size_of::<u32>())
    {
        return Err(CoffReadError::SectionNamePrefix {
            section: index,
            offset,
        });
    }
    let name = header
        .name(file.coff_symbol_table().strings())
        .map_err(|source| CoffReadError::SectionName {
            section: index,
            source,
        })?;
    let size = header.size_of_raw_data.get(LittleEndian);
    let backing = match header.coff_file_range() {
        None => CoffSectionBacking::Unbacked {
            size: ByteCount::new(u64::from(size)),
        },
        Some((0, 0)) => CoffSectionBacking::Unbacked {
            size: ByteCount::new(0),
        },
        Some((0, _)) => return Err(CoffReadError::SectionPointer { section: index }),
        Some((offset, _)) => CoffSectionBacking::Backed {
            offset: FileOffset::new(u64::from(offset)),
            bytes: header
                .coff_data(bytes)
                .map_err(|()| CoffReadError::SectionBacking { section: index })?,
        },
    };
    budget.charge::<CoffSection<'data>>(0)?;
    Ok(CoffSection::builder()
        .index(index)
        .header(header)
        .name(name)
        .backing(backing)
        .build())
}
