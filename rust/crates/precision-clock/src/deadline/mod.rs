use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::{Clock, SystemClock};

/// A cooperatively observed execution deadline on its original clock.
///
/// Expiration is observed by callers rather than interrupting execution.
#[derive(Debug, Clone)]
pub struct Deadline {
    clock: Arc<dyn Clock>,
    started: Instant,
    budget: Duration,
}

impl Deadline {
    /// The deadline `budget` after now on the operating system clock.
    #[must_use]
    pub fn starting_now(budget: Duration) -> Self {
        Self::starting_with(Arc::new(SystemClock), budget)
    }

    /// The deadline `budget` after the current instant of `clock`.
    #[must_use]
    pub fn starting_with(clock: Arc<dyn Clock>, budget: Duration) -> Self {
        let started = clock.now();
        Self {
            clock,
            started,
            budget,
        }
    }

    /// The time allowed.
    #[must_use]
    pub const fn budget(&self) -> Duration {
        self.budget
    }

    /// A capacity view on the same clock and original starting instant.
    #[must_use]
    pub fn with_budget(&self, budget: Duration) -> Self {
        Self {
            clock: Arc::clone(&self.clock),
            started: self.started,
            budget,
        }
    }

    /// The time elapsed since the deadline was set.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.clock.now().saturating_duration_since(self.started)
    }

    /// Whether the whole budget is spent.
    #[must_use]
    pub fn reached(&self) -> bool {
        self.elapsed() >= self.budget
    }

    /// Whether both deadlines retain the same clock, starting instant and budget.
    #[must_use]
    pub fn has_same_origin_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.clock, &other.clock)
            && self.started == other.started
            && self.budget == other.budget
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::{Deadline, ManualClock};

    #[test]
    fn clones_preserve_origin_but_a_fresh_start_or_clock_cannot_reset_it() {
        let clock = Arc::new(ManualClock::new());
        let budget = Duration::from_millis(100);
        let original = Deadline::starting_with(clock.clone(), budget);
        assert!(original.has_same_origin_as(&original.clone()));
        clock.advance(budget);
        assert!(original.reached());
        let restarted = Deadline::starting_with(clock, budget);
        assert!(!restarted.reached());
        assert!(!original.has_same_origin_as(&restarted));
        let another_clock = Deadline::starting_with(Arc::new(ManualClock::new()), budget);
        assert!(!original.has_same_origin_as(&another_clock));
    }

    #[test]
    fn a_budget_view_keeps_the_original_start_and_clock() {
        let clock = Arc::new(ManualClock::new());
        let parent = Deadline::starting_with(clock.clone(), Duration::from_millis(100));
        clock.advance(Duration::from_millis(40));
        let child = parent.with_budget(Duration::from_millis(50));
        assert!(!child.has_same_origin_as(&parent));
        clock.advance(Duration::from_millis(9));
        assert!(!child.reached());
        clock.advance(Duration::from_millis(1));
        assert!(child.reached());
        assert!(!parent.reached());
    }
}
