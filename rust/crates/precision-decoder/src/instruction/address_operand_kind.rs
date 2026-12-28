use serde::{Deserialize, Serialize};
/// Evidence supplied by an address-bearing operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddressOperandKind {
    /// An absolute memory operand, excluding thread segments.
    Memory,
    /// An immediate whose interpretation as an address is unproven.
    Immediate,
}
