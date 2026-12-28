use std::fmt::Debug;
use std::ops::ControlFlow;

/// A replayable validated numeric spelling with a source-relative origin.
pub trait SourceNumber: Debug {
    /// Absolute start offset in the original source.
    fn offset(&self) -> usize;

    /// Visits bytes until the consumer or original source stops.
    fn visit_bytes(&self, visitor: &mut dyn FnMut(u8) -> ControlFlow<()>) -> ControlFlow<()>;
}
