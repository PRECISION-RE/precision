use std::process;

use crate::cut_hook::CutHook;
use crate::cut_interrupt::CutInterrupt;
use crate::cut_point::CutPoint;

/// The hook that kills the process when it reaches one point, without unwinding or running any cleanup.
///
/// The binary installs it from the cut point named on its command line, so that a test can kill the daemon at
/// each point and check that the next start recovers.
#[derive(Debug, Clone, Copy)]
pub struct AbortAt {
    point: CutPoint,
}

impl AbortAt {
    /// Hook aborting the process at `point`.
    #[must_use]
    pub const fn new(point: CutPoint) -> Self {
        Self { point }
    }
}

impl CutHook for AbortAt {
    fn reached(&self, point: CutPoint) -> Result<(), CutInterrupt> {
        if point == self.point {
            process::abort();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{AbortAt, CutHook, CutPoint};

    #[test]
    fn another_point_does_not_abort() {
        let hook = AbortAt::new(CutPoint::new("chosen"));
        assert_eq!(hook.reached(CutPoint::new("other")), Ok(()));
    }
}
