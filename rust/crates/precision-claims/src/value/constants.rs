//! Length limits of the values a claim carries.

/// Longest symbol name, in bytes; room for a decorated C++ name.
pub(super) const MAX_SYMBOL_NAME_BYTES: usize = 4096;

/// Longest comment, in bytes.
pub(super) const MAX_COMMENT_BYTES: usize = 65_536;
