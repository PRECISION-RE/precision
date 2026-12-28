use std::fmt::Debug;

use crate::cut_interrupt::CutInterrupt;
use crate::cut_point::CutPoint;

/// What happens when a run reaches a cut point.
pub trait CutHook: Debug + Send + Sync {
    /// Called each time the run reaches `point`.
    ///
    /// # Errors
    ///
    /// [`CutInterrupt`] when the run must stop here; the caller returns it at once and does nothing more.
    fn reached(&self, point: CutPoint) -> Result<(), CutInterrupt>;
}
