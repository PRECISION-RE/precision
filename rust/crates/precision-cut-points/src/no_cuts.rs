use crate::cut_hook::CutHook;
use crate::cut_interrupt::CutInterrupt;
use crate::cut_point::CutPoint;

/// The hook that lets every run through.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCuts;

impl CutHook for NoCuts {
    fn reached(&self, _point: CutPoint) -> Result<(), CutInterrupt> {
        Ok(())
    }
}
