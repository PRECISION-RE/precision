use zerocopy::{FromBytes, Immutable, IntoBytes};

use super::super::RowKind;
use super::super::keys::NAMESPACE_KEY_LEN;
use super::super::namespace_rows::RowsDigest;
use super::location::{EDITION_KEY_BYTES, EditionKeyError, EditionLocation};
use super::source_key::EditionSourceKey;

const KIND_BYTES: usize = std::mem::size_of::<u8>();
const ITEM_PREFIX_BYTES: usize = EDITION_KEY_BYTES + KIND_BYTES;
pub(super) const MAX_ITEM_KEY_BYTES: usize = ITEM_PREFIX_BYTES + NAMESPACE_KEY_LEN;

/// The only faults checked while reading a kind and its suffix width.
pub(super) enum EditionItemShapeError {
    MissingKind { actual: usize },
    Length { actual: usize, kind: RowKind },
    Kind { tag: u8 },
}

impl From<EditionItemShapeError> for EditionItemKeyError {
    fn from(source: EditionItemShapeError) -> Self {
        match source {
            EditionItemShapeError::MissingKind { actual } => Self::Length {
                actual,
                expected: ITEM_PREFIX_BYTES,
            },
            EditionItemShapeError::Length { actual, kind } => Self::Length {
                actual,
                expected: ITEM_PREFIX_BYTES + kind.item_width(),
            },
            EditionItemShapeError::Kind { tag } => Self::Kind { tag },
        }
    }
}

/// A complete validated physical item key with its original borrowed suffix.
pub(crate) struct EditionItemKey<'a> {
    kind: RowKind,
    suffix: &'a [u8],
}

impl<'a> EditionItemKey<'a> {
    /// Validates both source identities, the kind and its exact suffix width.
    pub(crate) fn read(
        key: &'a [u8],
        source: EditionLocation,
    ) -> Result<Self, EditionItemKeyError> {
        Self::read_with_source(key, EditionSourceKey::Location(&source))
    }

    pub(super) fn read_with_source(
        key: &'a [u8],
        source: EditionSourceKey<'_>,
    ) -> Result<Self, EditionItemKeyError> {
        let prefix = key
            .get(..EDITION_KEY_BYTES)
            .ok_or(EditionItemKeyError::Length {
                actual: key.len(),
                expected: ITEM_PREFIX_BYTES,
            })?;
        source.require_key(prefix)?;
        let kind = Self::kind_after_source(key)?;
        let (_, suffix) = key.split_at(ITEM_PREFIX_BYTES);
        Ok(Self { kind, suffix })
    }

    /// Validates the kind and suffix of a key whose source prefix was checked.
    pub(super) fn kind_after_source(key: &[u8]) -> Result<RowKind, EditionItemKeyError> {
        Self::shape_after_source(key).map_err(Into::into)
    }

    pub(super) fn shape_after_source(key: &[u8]) -> Result<RowKind, EditionItemShapeError> {
        let tag = *key
            .get(EDITION_KEY_BYTES)
            .ok_or(EditionItemShapeError::MissingKind { actual: key.len() })?;
        let kind = RowKind::from_tag(tag).ok_or(EditionItemShapeError::Kind { tag })?;
        let expected = ITEM_PREFIX_BYTES + kind.item_width();
        if key.len() != expected {
            return Err(EditionItemShapeError::Length {
                actual: key.len(),
                kind,
            });
        }
        Ok(kind)
    }

    /// The kind whose suffix shape was validated.
    pub(crate) const fn kind(&self) -> RowKind {
        self.kind
    }

    /// The original claim digest or big-endian ordinal bytes.
    pub(crate) const fn suffix(&self) -> &'a [u8] {
        self.suffix
    }

    /// Requires the exact next ordinal within this validated source and kind.
    ///
    /// # Errors
    /// A claim key has no ordinal, or the stored ordinal differs.
    pub(crate) fn require_ordinal(&self, expected: u64) -> Result<(), EditionItemKeyError> {
        if self.kind == RowKind::Claim {
            return Err(EditionItemKeyError::OrdinalKind { kind: self.kind });
        }
        let bytes = self
            .suffix
            .try_into()
            .map_err(|_| EditionItemKeyError::SuffixLength {
                kind: self.kind,
                actual: self.suffix.len(),
                expected: std::mem::size_of::<u64>(),
            })?;
        let actual = u64::from_be_bytes(bytes);
        if actual != expected {
            return Err(EditionItemKeyError::Ordinal {
                kind: self.kind,
                expected,
                actual,
            });
        }
        Ok(())
    }
}

/// Hashes the original logical item frame before semantic key validation.
pub(super) fn update_item_digest(
    namespace: &[u8; NAMESPACE_KEY_LEN],
    physical_key: &[u8],
    digest: &mut RowsDigest,
    value: &[u8],
) {
    // The source-prefix visitor established the minimum physical key width.
    let (_, item) = physical_key.split_at(EDITION_KEY_BYTES);
    digest.update_parts(&[namespace, item], value);
}

/// A physical item key built without allocating storage.
pub(crate) struct EditionItemKeyBytes {
    bytes: EditionItemLayout,
    length: usize,
}

#[repr(C)]
#[derive(FromBytes, Immutable, IntoBytes)]
struct EditionItemLayout {
    source: [u8; EDITION_KEY_BYTES],
    kind: u8,
    suffix: [u8; NAMESPACE_KEY_LEN],
}

impl EditionItemKeyBytes {
    /// Binds an exact kind-specific suffix to its complete source.
    pub(crate) fn new(
        source: EditionLocation,
        kind: RowKind,
        suffix: &[u8],
    ) -> Result<Self, EditionItemKeyError> {
        if suffix.len() != kind.item_width() {
            return Err(EditionItemKeyError::SuffixLength {
                kind,
                actual: suffix.len(),
                expected: kind.item_width(),
            });
        }
        Ok(Self::with_exact_width(&source, kind, suffix))
    }

    pub(super) fn for_claim(source: &EditionLocation, digest: &[u8; NAMESPACE_KEY_LEN]) -> Self {
        const { assert!(RowKind::Claim.item_width() == NAMESPACE_KEY_LEN) };
        Self::with_exact_width(source, RowKind::Claim, digest)
    }

    fn with_exact_width(source: &EditionLocation, kind: RowKind, suffix: &[u8]) -> Self {
        let length = ITEM_PREFIX_BYTES + suffix.len();
        let mut bytes = EditionItemLayout {
            source: [0; EDITION_KEY_BYTES],
            kind: kind.tag(),
            suffix: [0; NAMESPACE_KEY_LEN],
        };
        source.write_key(&mut bytes.source);
        let (destination, _) = bytes.suffix.split_at_mut(suffix.len());
        destination.copy_from_slice(suffix);
        Self { bytes, length }
    }

    /// Copies an exact full-width key whose source and item kind have already been checked.
    pub(super) fn copy_full_key(key: &[u8; MAX_ITEM_KEY_BYTES]) -> Self {
        Self {
            bytes: zerocopy::transmute!(*key),
            length: MAX_ITEM_KEY_BYTES,
        }
    }

    /// The complete original physical key bytes.
    pub(crate) fn as_slice(&self) -> &[u8] {
        self.bytes.as_bytes().split_at(self.length).0
    }

    /// Complete source and kind prefix, excluding the validated item suffix.
    pub(crate) fn kind_prefix(&self) -> &[u8] {
        self.bytes.as_bytes().split_at(ITEM_PREFIX_BYTES).0
    }
}

/// A physical item key cannot belong to the requested complete source.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EditionItemKeyError {
    #[error(transparent)]
    Source(#[from] EditionKeyError),
    #[error("item key has {actual} bytes; expected {expected}")]
    Length { actual: usize, expected: usize },
    #[error("item key has unknown kind {tag}")]
    Kind { tag: u8 },
    #[error("{kind:?} item suffix has {actual} bytes; expected {expected}")]
    SuffixLength {
        kind: RowKind,
        actual: usize,
        expected: usize,
    },
    #[error("{kind:?} item key has no ordinal")]
    OrdinalKind { kind: RowKind },
    #[error("{kind:?} item ordinal is {actual}; expected {expected}")]
    Ordinal {
        kind: RowKind,
        expected: u64,
        actual: u64,
    },
}

#[cfg(test)]
mod tests;
