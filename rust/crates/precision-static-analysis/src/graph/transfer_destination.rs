use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Terminal evidence after following unconditional near jumps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferDestination {
    /// Decoded instruction with known semantics other than an unconditional jump.
    Code(VirtualAddress),
    /// Loader-declared import address slot; its runtime contents remain unknown.
    ImportSlot(VirtualAddress),
    /// Indirect transfer instruction without an identified imported destination.
    Indirect(VirtualAddress),
    /// Target without a successfully decoded instruction.
    Undecoded(VirtualAddress),
    /// Decoded instruction whose control-flow semantics are unavailable.
    UnknownSemantics(VirtualAddress),
    /// First repeated jump instruction in the chain.
    Cycle(VirtualAddress),
}
