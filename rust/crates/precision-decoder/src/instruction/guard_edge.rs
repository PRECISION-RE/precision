/// The successor of a conditional branch that leads to the code the branch guards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardEdge {
    /// The branch is taken and control reaches its encoded destination.
    Taken,
    /// The branch is not taken and control reaches the next instruction.
    Fallthrough,
}
