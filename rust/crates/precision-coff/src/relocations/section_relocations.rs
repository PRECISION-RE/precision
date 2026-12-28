use object::SectionIndex;
use precision_pass_host::PassBudget;

use super::CoffRelocationRecord;
use crate::{CoffMaterial, CoffReadError};

impl<'data> CoffMaterial<'data> {
    /// Every exact raw relocation record of one section, in table order, charged to the pass budget.
    ///
    /// # Errors
    /// Original section, relocation table or cumulative pass refusal.
    pub fn section_relocations(
        &self,
        index: SectionIndex,
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<CoffRelocationRecord<'data>>, CoffReadError> {
        let mut records = Vec::new();
        if let Some(mut cursor) = self.relocations(index, budget)? {
            while let Some(record) = cursor.next_record(budget)? {
                budget.charge_storage::<CoffRelocationRecord<'data>>(0)?;
                records.push(record);
            }
        }
        Ok(records)
    }
}
