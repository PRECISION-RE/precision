//! Names and layout of the listings.

/// The command that shows the code of a function.
pub(super) const FUNCTION_COMMAND: &str = "disassemble-function";

/// The command that shows the code of a range.
pub(super) const RANGE_COMMAND: &str = "disassemble-range";

/// The command that shows the linear disassembly of a section.
pub(super) const LINEAR_COMMAND: &str = "disassemble-linear";

/// Hexadecimal digits an address is padded to.
pub(super) const ADDRESS_WIDTH: usize = 8;

/// Columns of the bytes of an instruction, those of eight bytes; a longer instruction pushes its text right.
pub(super) const BYTES_WIDTH: usize = 23;

/// Columns of a mnemonic before its operands.
pub(super) const MNEMONIC_WIDTH: usize = 7;

/// Columns of an instruction before the note beside it.
pub(super) const INSTRUCTION_WIDTH: usize = 34;

/// What starts a comment line or a note.
pub(super) const COMMENT_PREFIX: &str = "; ";

/// What a page with nothing left to show says.
pub(super) const END_OF_CODE: &str = "the code ends here";
