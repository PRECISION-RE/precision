/// How an instruction other than a call or a return moves the 32-bit stack pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackChange {
    /// It takes this many bytes, or releases them when the number is negative.
    Takes(i32),
    /// The stack pointer becomes the frame register plus this displacement.
    FrameAddress(i32),
    /// The frame is closed: the stack pointer takes its value, and the saved frame register comes back.
    ClosesFrame,
}
