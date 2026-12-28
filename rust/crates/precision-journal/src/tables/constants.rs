/// Address-key image tag for file offsets.
pub(super) const FILE_IMAGE_TAG: u8 = 0;
/// Address-key image tag for runtime addresses.
pub(super) const RUNTIME_IMAGE_TAG: u8 = 1;
/// Type-key discriminator; the type key also has its distinct encoded length.
pub(super) const TYPE_ELEMENT_TAG: u8 = 2;
/// Bytes in a binary input identity digest.
pub(super) const INPUT_KEY_BYTES: usize = 32;
/// Bytes in an encoded address.
pub(super) const ADDRESS_KEY_BYTES: usize = 8;
/// Address key length: input identity, image tag and big-endian address.
pub(super) const ADDRESS_ELEMENT_KEY_BYTES: usize = INPUT_KEY_BYTES + 1 + ADDRESS_KEY_BYTES;
/// Type key length: discriminator and semantic identity digest.
pub(super) const TYPE_ELEMENT_KEY_BYTES: usize = 1 + precision_types::TYPE_ID_DIGEST_BYTES;
