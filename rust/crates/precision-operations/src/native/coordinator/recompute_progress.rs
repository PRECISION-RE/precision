use precision_pass_host::{PassBudget, PassStop};

use super::RecomputeResult;

/// Borrowed original outcomes and successful projections preceding the current attempt.
///
/// ```compile_fail
/// fn escape(progress: precision_operations::RecomputeProgress<'_, ()>)
///     -> &'static [precision_operations::RecomputeResult]
/// {
///     progress.completed()
/// }
/// ```
#[derive(Debug)]
pub struct RecomputeProgress<'a, T> {
    completed: &'a [RecomputeResult],
    projections: &'a [T],
}

impl<'a, T> RecomputeProgress<'a, T> {
    pub(crate) fn reserve(budget: &mut PassBudget<'_>) -> Result<(), PassStop> {
        budget.charge_payload(size_of::<Self>())
    }

    pub(crate) const fn new(completed: &'a [RecomputeResult], projections: &'a [T]) -> Self {
        Self {
            completed,
            projections,
        }
    }

    /// Every completed success or refusal in its original coordinator order.
    #[must_use]
    pub const fn completed(&self) -> &'a [RecomputeResult] {
        self.completed
    }

    /// One original projection per successful completed outcome, in the same order.
    #[must_use]
    pub const fn projections(&self) -> &'a [T] {
        self.projections
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn progress_borrows_nonclone_projection_storage_without_transferring_it() {
        let projections = [AtomicUsize::new(7), AtomicUsize::new(11)];
        let completed = Vec::new();
        let progress = RecomputeProgress::new(&completed, &projections);
        assert_eq!(progress.completed().as_ptr(), completed.as_ptr());
        assert_eq!(progress.projections().as_ptr(), projections.as_ptr());
        assert_eq!(progress.projections()[1].load(Ordering::SeqCst), 11);
        assert_eq!(
            size_of_val(&progress),
            size_of::<&[RecomputeResult]>() + size_of::<&[AtomicUsize]>()
        );
    }

    #[test]
    fn borrowed_frame_uses_original_cumulative_memory_and_sibling_storage() {
        let exact = 32 + size_of::<RecomputeProgress<'_, ()>>();
        for limit in [exact - 1, exact] {
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(limit as u64)
                .build();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut budget = PassBudget::new(&context);
            budget.charge_payload(32).unwrap();
            if limit == exact - 1 {
                assert!(
                    matches!(RecomputeProgress::<()>::reserve(&mut budget), Err(PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })) if actual == limit as u64 && attempted == exact as u64)
                );
            } else {
                RecomputeProgress::<()>::reserve(&mut budget).unwrap();
                assert!(
                    matches!(budget.charge_payload(1), Err(PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })) if actual == exact as u64 && attempted == exact as u64 + 1)
                );
            }
        }
    }
}
