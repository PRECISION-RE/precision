use serde::{Deserialize, Serialize};
/// Architectural edge; unresolved transfers retain their kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeKind {
    /// Ordinary continuation.
    Fallthrough,
    /// Encoded branch destination.
    Branch,
    /// Near call destination.
    Call,
    /// Unconditional jump to another established entry.
    TailCall,
    /// Call through an unresolved register or memory operand.
    IndirectCall,
    /// Jump through an unresolved register or memory operand.
    IndirectJump,
    /// Return through stack or privileged state.
    Return,
    /// Software interrupt or system transition.
    Interrupt,
    /// Architectural exception.
    Exception,
    /// Transfer requiring segment state.
    FarTransfer,
    /// Decoder supplies no control-flow semantics.
    Unknown,
    /// Destination supported by a slot of an indexed table whose index is bounded.
    SwitchCase,
}
