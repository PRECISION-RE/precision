use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::Clock;

/// A clock that moves by a fixed step at every read, so a deadline spends its budget on its own checks.
#[derive(Debug)]
pub struct SteppingClock {
    base: Instant,
    step: Duration,
    elapsed: Mutex<Duration>,
}

impl SteppingClock {
    /// A clock reading its base instant first, then moving forward by `step` at each read.
    #[must_use]
    pub fn new(step: Duration) -> Self {
        Self {
            base: Instant::now(),
            step,
            elapsed: Mutex::new(Duration::ZERO),
        }
    }
}

impl Clock for SteppingClock {
    fn now(&self) -> Instant {
        let mut elapsed = self.elapsed.lock().unwrap_or_else(PoisonError::into_inner);
        let current = self.base + *elapsed;
        *elapsed += self.step;
        current
    }
}
