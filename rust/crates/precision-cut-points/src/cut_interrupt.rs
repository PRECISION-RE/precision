use thiserror::Error;

use crate::cut_point::CutPoint;

/// The run was interrupted at a cut point; the code that receives it stops at once, as a crash would.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the run was interrupted at the cut point {point}")]
pub struct CutInterrupt {
    point: CutPoint,
}

impl CutInterrupt {
    /// Interruption at `point`.
    #[must_use]
    pub const fn new(point: CutPoint) -> Self {
        Self { point }
    }

    /// The point where the run was interrupted.
    #[must_use]
    pub const fn point(&self) -> CutPoint {
        self.point
    }
}
