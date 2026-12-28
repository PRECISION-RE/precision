//! Length limits of the text fields of an attribution record.

/// Longest client name, in bytes.
pub(super) const MAX_CLIENT_NAME_BYTES: usize = 64;

/// Longest author name, in bytes.
pub(super) const MAX_AUTHOR_NAME_BYTES: usize = 128;

/// Longest declared model name, in bytes.
pub(super) const MAX_MODEL_NAME_BYTES: usize = 128;
