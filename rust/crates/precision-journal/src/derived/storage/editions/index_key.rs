use precision_claims::ClaimId;

use super::super::keys::NAMESPACE_KEY_LEN;
use super::location::{EDITION_KEY_BYTES, EditionKeyError, EditionLocation};
use super::source_key::EditionSourceKey;

pub(super) const ELEMENT_LENGTH_BYTES: usize = std::mem::size_of::<u32>();
pub(super) const INDEX_SUFFIX_BYTES: usize = EDITION_KEY_BYTES + NAMESPACE_KEY_LEN;

/// Decoded element length and complete physical element-index key length.
///
/// # Errors
/// An unrepresentable element size or overflowing complete key size.
pub(super) fn element_shape(declared: u32) -> Result<(usize, usize), EditionIndexKeyError> {
    let element_length = usize::try_from(declared)
        .map_err(|source| EditionIndexKeyError::ElementLength { declared, source })?;
    let expected = ELEMENT_LENGTH_BYTES
        .checked_add(element_length)
        .and_then(|length| length.checked_add(INDEX_SUFFIX_BYTES))
        .ok_or(EditionIndexKeyError::LengthOverflow { declared })?;
    Ok((element_length, expected))
}

type ClaimDigest = [u8; NAMESPACE_KEY_LEN];
type SourceKey = [u8; EDITION_KEY_BYTES];

fn owner_parts(key: &[u8]) -> Result<(&ClaimDigest, &SourceKey), EditionIndexKeyError> {
    let incorrect_length = || EditionIndexKeyError::Length {
        actual: key.len(),
        expected: INDEX_SUFFIX_BYTES,
    };
    let (claim, source) = key.split_first_chunk().ok_or_else(incorrect_length)?;
    let source = source.try_into().map_err(|_| incorrect_length())?;
    Ok((claim, source))
}

struct ElementIndexParts<'a> {
    element: &'a [u8],
    source: &'a SourceKey,
    claim: &'a ClaimDigest,
}

fn element_parts(key: &[u8]) -> Result<ElementIndexParts<'_>, EditionIndexKeyError> {
    let (length, rest) =
        key.split_first_chunk::<ELEMENT_LENGTH_BYTES>()
            .ok_or(EditionIndexKeyError::Length {
                actual: key.len(),
                expected: ELEMENT_LENGTH_BYTES,
            })?;
    let (element_length, expected) = element_shape(u32::from_be_bytes(*length))?;
    let incorrect_length = || EditionIndexKeyError::Length {
        actual: key.len(),
        expected,
    };
    let (element, suffix) = rest
        .split_at_checked(element_length)
        .ok_or_else(incorrect_length)?;
    let (source, claim) = suffix.split_first_chunk().ok_or_else(incorrect_length)?;
    let claim = claim.try_into().map_err(|_| incorrect_length())?;
    Ok(ElementIndexParts {
        element,
        source,
        claim,
    })
}

/// The validated source and claim of an original secondary-index key.
pub(crate) struct EditionIndexKey<'a> {
    claim: &'a ClaimDigest,
}

impl<'a> EditionIndexKey<'a> {
    /// Original logical namespace bytes of a complete owner-index key.
    pub(crate) fn owner_namespace_key(key: &'a [u8]) -> Result<&'a [u8], EditionIndexKeyError> {
        let (_, source) = owner_parts(key)?;
        let (namespace, _) = EditionLocation::key_digests(source)?;
        Ok(namespace)
    }

    /// Original logical namespace bytes of a complete element-index key.
    pub(crate) fn element_namespace_key(key: &'a [u8]) -> Result<&'a [u8], EditionIndexKeyError> {
        let ElementIndexParts { source, .. } = element_parts(key)?;
        let (namespace, _) = EditionLocation::key_digests(source)?;
        Ok(namespace)
    }

    /// Requires the empty value of a physical secondary-index row.
    ///
    /// # Errors
    /// The index row contains unexpected value bytes.
    pub(crate) fn require_empty_value(value: &[u8]) -> Result<(), EditionIndexKeyError> {
        if !value.is_empty() {
            return Err(EditionIndexKeyError::NonemptyValue {
                actual: value.len(),
            });
        }
        Ok(())
    }

    /// An owner key ordered by claim, namespace and complete production identity.
    pub(super) fn owner(
        key: &'a [u8],
        source: EditionSourceKey<'_>,
    ) -> Result<Self, EditionIndexKeyError> {
        let (claim, owner) = owner_parts(key)?;
        source.require_key(owner)?;
        Ok(Self { claim })
    }

    /// An element key ordered by encoded element, source and claim.
    pub(super) fn element(
        key: &'a [u8],
        source: EditionSourceKey<'_>,
        element: &[u8],
    ) -> Result<Self, EditionIndexKeyError> {
        let ElementIndexParts {
            element: actual_element,
            source: physical_source,
            claim,
        } = element_parts(key)?;
        if actual_element != element {
            return Err(EditionIndexKeyError::Element);
        }
        source.require_key(physical_source)?;
        Ok(Self { claim })
    }

    /// Reads an owner index's complete source for its reverse item lookup.
    ///
    /// # Errors
    /// The original key does not have the complete owner-index shape.
    pub(crate) fn read_owner(
        key: &'a [u8],
    ) -> Result<(EditionLocation, Self), EditionIndexKeyError> {
        let (claim, source) = owner_parts(key)?;
        Ok((EditionLocation::from_key(source)?, Self { claim }))
    }

    /// Reads an element index's source, claim and original encoded element.
    ///
    /// # Errors
    /// The original declared length or complete source/index shape is invalid.
    pub(crate) fn read_element(
        key: &'a [u8],
    ) -> Result<(EditionLocation, Self, &'a [u8]), EditionIndexKeyError> {
        let ElementIndexParts {
            element,
            source,
            claim,
        } = element_parts(key)?;
        Ok((EditionLocation::from_key(source)?, Self { claim }, element))
    }

    /// Requires the index to name the exact claim its item declares.
    pub(crate) fn require_claim(&self, claim: ClaimId) -> Result<(), EditionIndexKeyError> {
        self.require_claim_digest(claim.digest())
    }

    /// Requires the physical index to name the original checked claim digest.
    pub(super) fn require_claim_digest(
        &self,
        claim: &[u8; NAMESPACE_KEY_LEN],
    ) -> Result<(), EditionIndexKeyError> {
        if self.claim != claim {
            return Err(EditionIndexKeyError::Claim {
                expected: ClaimId::from_digest(*claim),
                actual: ClaimId::from_digest(*self.claim),
            });
        }
        Ok(())
    }

    /// Original claim bytes for the reverse lookup in this validated source.
    pub(crate) const fn claim(&self) -> &'a ClaimDigest {
        self.claim
    }
}

/// An index cannot bind its element, complete production source or claim.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EditionIndexKeyError {
    #[error("secondary-index value contains {actual} bytes; expected an empty value")]
    NonemptyValue {
        /// Original physical value length.
        actual: usize,
    },
    #[error(transparent)]
    Source(#[from] EditionKeyError),
    #[error("index key has {actual} bytes; expected {expected}")]
    Length { actual: usize, expected: usize },
    #[error("index element length {declared} cannot fit the host size")]
    ElementLength {
        declared: u32,
        #[source]
        source: std::num::TryFromIntError,
    },
    #[error("encoded element has {count} bytes, beyond the index length representation")]
    EncodingLength {
        /// Complete canonical element byte count.
        count: u64,
        /// Original unsigned-length conversion refusal.
        #[source]
        source: std::num::TryFromIntError,
    },
    #[error("index key size overflows for declared element length {declared}")]
    LengthOverflow { declared: u32 },
    #[error("index key element differs from the claim element")]
    Element,
    #[error("index claim {actual:?} differs from {expected:?}")]
    Claim { expected: ClaimId, actual: ClaimId },
}

#[cfg(test)]
mod tests;
