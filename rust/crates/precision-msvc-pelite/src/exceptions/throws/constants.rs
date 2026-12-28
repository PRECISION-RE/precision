/// Opcode of `push imm32`, by which compiled code hands the address of a `_ThrowInfo` to the runtime.
pub(super) const PUSH_IMMEDIATE_OPCODE: u8 = 0x68;
/// Bytes of a `push imm32` instruction: the opcode and the address.
pub(super) const PUSH_IMMEDIATE_BYTES: usize = 5;
