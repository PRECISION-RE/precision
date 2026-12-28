//! Layout of the lines of a disassembly document.

/// Smallest number of hexadecimal digits of an address; a 32-bit address fills it.
pub(super) const MIN_ADDRESS_DIGITS: usize = 8;

/// Maximum hexadecimal width of a full virtual address.
pub(super) const MAX_ADDRESS_DIGITS: usize = 16;

/// Hexadecimal digits in one byte.
pub(super) const BYTE_HEX_DIGITS: usize = 2;

/// Prefix of a hexadecimal byte literal.
pub(super) const HEX_PREFIX: &str = "0x";

/// Text between the address and the rest of a line.
pub(super) const ADDRESS_SEPARATOR: &str = "  ";

/// Text between a mnemonic and its first operand.
pub(super) const MNEMONIC_SEPARATOR: &str = " ";

/// Text between two operands.
pub(super) const OPERAND_SEPARATOR: &str = ", ";

/// Mnemonic written for a byte that starts no instruction.
pub(super) const INVALID_BYTE_MNEMONIC: &str = "db";

/// Text between the lines of the document.
pub(super) const LINE_SEPARATOR: &str = "\n";
