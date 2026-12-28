use std::collections::BTreeSet;

use crate::{PassBudget, PassStop};

/// Admit one unattempted work item, preserving existing pending and attempted identities.
///
/// # Errors
/// Original queue, cardinality, memory or cooperative deadline refusal before insertion.
#[bon::builder]
pub fn enqueue_once<T: Ord>(
    queue: &mut BTreeSet<T>,
    attempted: &BTreeSet<T>,
    address: T,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    if !attempted.contains(&address) && !queue.contains(&address) {
        budget.queue(queue.len().saturating_add(1))?;
        budget.charge::<T>(0)?;
        queue.insert(address);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Deadline, PassContext};
    use precision_resource_bounds::{BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner};

    #[test]
    fn duplicate_and_attempted_work_does_not_consume_another_entry() {
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_now(bounds.pass_time_budget()))
            .build();
        let mut budget = PassBudget::new(&context);
        let mut queue = BTreeSet::new();
        let attempted = BTreeSet::from([2_u32]);
        for address in [1, 1, 2] {
            enqueue_once()
                .queue(&mut queue)
                .attempted(&attempted)
                .address(address)
                .budget(&mut budget)
                .call()
                .unwrap();
        }
        assert_eq!(queue, BTreeSet::from([1]));
        assert!(
            enqueue_once()
                .queue(&mut queue)
                .attempted(&attempted)
                .address(3)
                .budget(&mut budget)
                .call()
                .is_err()
        );
        assert_eq!(queue, BTreeSet::from([1]));
    }
}
