use std::collections::{BTreeMap, BTreeSet};

use object::{LittleEndian, SectionIndex};
use precision_coff::{
    CoffMaterial, CoffRelocationField, CoffRelocationRecord, CoffSection, CoffSectionBacking,
    CoffSymbolDomain,
};
use precision_pass_host::PassBudget;

use super::CoffTableLayout;
use super::constants::TABLE_ENTRY_BYTES;
use crate::CoffFlowError;

impl<'data> CoffTableLayout<'data> {
    /// The layout of one backed section, read from its own relocation records and symbols.
    ///
    /// # Errors
    /// Absent section, unbacked section, absent symbol table, or an original read or pass refusal.
    pub fn read(
        material: &CoffMaterial<'data>,
        section_index: SectionIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CoffFlowError> {
        let section = material
            .section(section_index, budget)?
            .ok_or(CoffFlowError::NoSection)?;
        let records = material.section_relocations(section_index, budget)?;
        Self::from_records(material, &section, &records, budget)
    }

    /// The layout of one backed section from relocation records already read for that section.
    ///
    /// # Errors
    /// Unbacked section, absent symbol table, or an original read or pass refusal.
    pub(crate) fn from_records(
        material: &CoffMaterial<'data>,
        section: &CoffSection<'_>,
        records: &[CoffRelocationRecord<'data>],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CoffFlowError> {
        let CoffSectionBacking::Backed { bytes, .. } = section.backing else {
            return Err(CoffFlowError::UnbackedSection {
                section: section.index,
            });
        };
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let executable = section
            .header
            .characteristics
            .get(LittleEndian)
            .contains(object::pe::IMAGE_SCN_MEM_EXECUTE);
        let (absolute_fields, foreign_fields) = field_sets(records, section.index, budget)?;
        let labels = section_labels(material, section.index, budget)?;
        Ok(Self::new(
            section.index,
            size,
            executable,
            absolute_fields,
            foreign_fields,
            labels,
        ))
    }
}

/// The DIR32 record of every absolute field, and the offsets of the other four-byte fields, of one section.
///
/// A field with several DIR32 records keeps the first one in table order.
fn field_sets<'data>(
    records: &[CoffRelocationRecord<'data>],
    section_index: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<(BTreeMap<u32, CoffRelocationRecord<'data>>, BTreeSet<u32>), CoffFlowError> {
    let mut absolute_fields = BTreeMap::new();
    let mut foreign_fields = BTreeSet::new();
    for record in records
        .iter()
        .filter(|record| record.section == section_index)
    {
        budget.checkpoint()?;
        let CoffRelocationField::Encoded {
            bytes: field_bytes, ..
        } = record.field
        else {
            continue;
        };
        if u32::try_from(field_bytes.len()) != Ok(TABLE_ENTRY_BYTES) {
            continue;
        }
        let field_start = record.raw.virtual_address.get(LittleEndian);
        if record.relocation_type() == object::pe::IMAGE_REL_I386_DIR32 {
            absolute_fields.entry(field_start).or_insert(*record);
        } else {
            foreign_fields.insert(field_start);
        }
    }
    Ok((absolute_fields, foreign_fields))
}

/// Section offsets of the defined symbols of one section, excluding its section definition.
fn section_labels(
    material: &CoffMaterial<'_>,
    section_index: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<u32>, CoffFlowError> {
    let Some(mut symbols) = material.symbols() else {
        return Err(CoffFlowError::NoSymbolTable);
    };
    let mut labels = BTreeSet::new();
    while let Some(symbol) = symbols.next_record(budget)? {
        if CoffSymbolDomain::classify(symbol.section_number, symbol.value)
            != CoffSymbolDomain::Section(section_index)
        {
            continue;
        }
        if material.section_definition(symbol.index, budget)?.is_some() {
            continue;
        }
        labels.insert(symbol.value);
    }
    Ok(labels)
}

#[cfg(test)]
mod tests {

    use object::SectionIndex;
    use precision_coff::CoffMaterial;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;

    use super::section_labels;
    use crate::CoffFlowError;

    #[test]
    fn a_source_without_symbol_table_is_refused_as_no_symbol_table() {
        let bytes = precision_fixtures::short_import_object();
        let bounds = ResourceBounds::default();
        let ctx = precision_fixtures::checked_pass_context(
            &bounds,
            CoffMaterial::resource_declarations(),
        );
        let mut budget = PassBudget::new(&ctx);
        let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

        assert!(matches!(
            section_labels(&material, SectionIndex(1), &mut budget),
            Err(CoffFlowError::NoSymbolTable)
        ));
    }
}
