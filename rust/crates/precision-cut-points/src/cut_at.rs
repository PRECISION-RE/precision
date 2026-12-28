use std::sync::atomic::{AtomicU64, Ordering};

use crate::cut_hook::CutHook;
use crate::cut_interrupt::CutInterrupt;
use crate::cut_point::CutPoint;

/// The hook that interrupts the run the first time it reaches one point and lets every later run through.
#[derive(Debug)]
pub struct CutAt {
    point: CutPoint,
    hits: AtomicU64,
}

impl CutAt {
    /// Hook interrupting at `point`.
    #[must_use]
    pub const fn new(point: CutPoint) -> Self {
        Self {
            point,
            hits: AtomicU64::new(0),
        }
    }

    /// How many times the chosen point was reached.
    #[must_use]
    pub fn hits(&self) -> u64 {
        self.hits.load(Ordering::SeqCst)
    }
}

impl CutHook for CutAt {
    fn reached(&self, point: CutPoint) -> Result<(), CutInterrupt> {
        if point == self.point && self.hits.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(CutInterrupt::new(point))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CutAt, CutHook, CutInterrupt, CutPoint};

    const CHOSEN: CutPoint = CutPoint::new("chosen");
    const OTHER: CutPoint = CutPoint::new("other");

    #[test]
    fn the_chosen_point_interrupts_the_first_run_only() {
        let hook = CutAt::new(CHOSEN);
        assert_eq!(hook.reached(CHOSEN), Err(CutInterrupt::new(CHOSEN)));
        assert_eq!(hook.reached(CHOSEN), Ok(()));
        assert_eq!(hook.hits(), 2);
    }

    #[test]
    fn another_point_never_interrupts() {
        let hook = CutAt::new(CHOSEN);
        assert_eq!(hook.reached(OTHER), Ok(()));
        assert_eq!(hook.hits(), 0);
    }
}
