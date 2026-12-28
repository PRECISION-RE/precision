use object::SymbolIndex;
use precision_pass_host::PassBudget;

use super::{CoffSectionDefinition, read_definition::read_section_definition};
use crate::material::{MaterialKind, ObjectFile};
use crate::{CoffMaterial, CoffReadError};

impl<'data> CoffMaterial<'data> {
    /// Original section auxiliary at a validated primary index, without ownership qualification.
    ///
    /// # Errors
    /// Absent/auxiliary index, invalid auxiliary count, native layout or original pass refusal.
    pub fn section_definition(
        &self,
        index: SymbolIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CoffSectionDefinition<'data>>, CoffReadError> {
        let Some(original) = self.symbol(index, budget)? else {
            return Ok(None);
        };
        match &self.kind {
            MaterialKind::Object(ObjectFile::Ordinary(file)) => {
                read_section_definition(file, original, budget)
            }
            MaterialKind::Object(ObjectFile::Big(file)) => {
                read_section_definition(file, original, budget)
            }
            MaterialKind::Import { .. } => Ok(None),
        }
    }
}
