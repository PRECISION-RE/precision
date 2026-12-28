//! Constants of the identity module.

/// Length of a SHA-256 digest, in bytes.
pub(super) const SHA256_DIGEST_BYTES: usize = 32;

/// Length of the lowercase hexadecimal form of a SHA-256 digest, in characters.
pub const SHA256_HEX_CHARS: usize = 2 * SHA256_DIGEST_BYTES;
