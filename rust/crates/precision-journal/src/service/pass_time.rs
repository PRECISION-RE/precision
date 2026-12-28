use precision_clock::Clock;
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::{DerivedError, JournalError};

/// Checks the original operation start without resetting its cumulative deadline.
pub(super) fn check(
    bounds: &ResourceBounds,
    clock: &dyn Clock,
    started: std::time::Instant,
) -> Result<(), JournalError> {
    let elapsed = clock.now().saturating_duration_since(started);
    bounds
        .check(
            ResourceBound::PassTimeBudget,
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        )
        .map_err(DerivedError::from)?;
    Ok(())
}
