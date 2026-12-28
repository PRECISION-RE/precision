use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::ResourceBound;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::{QueryError, TimedActivity};
use crate::{NativeProducerError, OperationError, Operations};

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// The error a query reports when its budget stops its search.
    #[must_use]
    pub fn query_stop(&self, stop: PassStop) -> OperationError {
        match stop {
            PassStop::DeadlineReached => QueryError::TimeBudget {
                activity: TimedActivity::Search,
                bound: ResourceBound::PassTimeBudget,
                limit: self.bounds().limit(ResourceBound::PassTimeBudget),
            }
            .into(),
            stop => NativeProducerError::from(stop).into(),
        }
    }

    /// Runs the search and the response projection of one query under the budget of a request of its own.
    ///
    /// The projection's own refusal is returned as its value while the time budget lasts.
    ///
    /// # Errors
    ///
    /// [`QueryError::TimeBudget`] once the time budget is spent, and a publication refusal.
    pub fn project_query<T, E>(
        &self,
        project: impl FnOnce(&mut PassBudget<'_>) -> Result<T, E>,
    ) -> Result<Result<T, E>, OperationError> {
        let (owner, context) = self.retention_scope();
        let mut budget = PassBudget::new(&context);
        let projected = project(&mut budget);
        budget.checkpoint().map_err(|stop| self.query_stop(stop))?;
        if projected.is_ok() {
            owner
                .validate_publication()
                .map_err(PassStop::from)
                .map_err(NativeProducerError::from)?;
        }
        Ok(projected)
    }
}
