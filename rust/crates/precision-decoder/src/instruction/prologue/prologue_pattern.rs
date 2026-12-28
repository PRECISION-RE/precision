/// Recognized 32-bit frame setup patterns retained as entry hypotheses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProloguePattern {
    /// Preserve EBP and copy ESP into EBP.
    FramePointer,
    /// EDI identity move before the frame-pointer setup.
    HotpatchFramePointer,
    /// ENTER with zero lexical nesting.
    EnterFrame,
}
