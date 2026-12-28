//! Widths of the structures the reader decodes itself.

/// Width in bytes of a 32-bit address or relative address in the tables of a PE32 image.
pub(crate) const ADDRESS_WIDTH_BYTES: usize = 4;

/// Width in bytes of the size field that opens the load configuration directory.
pub(crate) const LOAD_CONFIGURATION_SIZE_FIELD_BYTES: usize = 4;

/// Maximum decimal width of a PE export ordinal.
pub(crate) const EXPORT_ORDINAL_DECIMAL_BYTES: usize = 5;
