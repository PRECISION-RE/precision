use std::collections::BTreeMap;

use precision_pass_host::{PassBudget, PassStop};

/// Bytes from one entry of a `CatchableTypeArray` to the next.
const ENTRY_BYTES: u64 = size_of::<u32>() as u64;

/// Runs of consecutive entries that name a type, each read once however many arrays overlap it.
#[derive(Default)]
pub(super) struct NamingRuns {
    /// The slot that ends each run already read, by the alignment of its slots and the slot that starts it.
    ends: BTreeMap<(u64, u64), u64>,
}

impl NamingRuns {
    /// The first entry slot at or after `start` for which `names_a_type` answers no.
    ///
    /// # Errors
    /// A spent pass deadline or resource bound.
    pub(super) fn end(
        &mut self,
        start: u64,
        names_a_type: impl Fn(u64) -> bool,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, PassStop> {
        let alignment = start % ENTRY_BYTES;
        if let Some((_, &end)) = self
            .ends
            .range((alignment, 0)..=(alignment, start))
            .next_back()
            && start <= end
        {
            return Ok(end);
        }
        let mut slot = start;
        loop {
            budget.checkpoint()?;
            if let Some(&end) = self.ends.get(&(alignment, slot)) {
                slot = end;
                break;
            }
            if !names_a_type(slot) {
                break;
            }
            slot = slot.saturating_add(ENTRY_BYTES);
        }
        budget.charge_storage::<(u64, u64, u64)>(0)?;
        self.ends.insert((alignment, start), slot);
        Ok(slot)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_pass_host::{PassBudget, PassContext};
    use precision_resource_bounds::ResourceBounds;

    use super::NamingRuns;

    #[test]
    fn overlapping_queries_read_each_slot_once() {
        let context: PassContext = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        let mut runs = NamingRuns::default();
        let reads = Cell::new(0);
        // Slots 100 to 196 name a type, and slot 200 does not.
        let names_a_type = |slot| {
            reads.set(reads.get() + 1);
            slot < 200
        };
        assert_eq!(runs.end(140, names_a_type, &mut budget).unwrap(), 200);
        assert_eq!(runs.end(100, names_a_type, &mut budget).unwrap(), 200);
        assert_eq!(runs.end(160, names_a_type, &mut budget).unwrap(), 200);
        assert_eq!(runs.end(200, names_a_type, &mut budget).unwrap(), 200);
        // Fifteen slots from 140 to 196, the slot at 200, and ten slots from 100 to 136.
        assert_eq!(reads.get(), 26);
    }
}
