use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use super::super::cursor::namespace_from_digest;
use super::super::keys::NAMESPACE_KEY_LEN;
use super::identity::EditionIdentity;

/// Namespace ownership followed by its complete producing-envelope identity.
pub(crate) const EDITION_KEY_BYTES: usize = NAMESPACE_KEY_LEN + NAMESPACE_KEY_LEN;

/// Immutable production location inside one routed physical family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EditionLocation {
    pub(crate) namespace: NamespaceId,
    pub(crate) edition: EditionIdentity,
}

impl EditionLocation {
    /// Fixed source key binding logical namespace and complete production identity.
    pub(crate) fn key(self) -> [u8; EDITION_KEY_BYTES] {
        Self::key_for(&self.namespace, &self.edition)
    }

    pub(super) fn key_for(
        namespace: &NamespaceId,
        edition: &EditionIdentity,
    ) -> [u8; EDITION_KEY_BYTES] {
        Self::key_for_digest(namespace.identity_ref().digest(), edition.digest())
    }

    /// Writes the exact physical prefix into its admitted destination.
    pub(super) fn write_key(&self, destination: &mut [u8; EDITION_KEY_BYTES]) {
        Self::write_key_digests(
            destination,
            self.namespace.identity_ref().digest(),
            self.edition.digest(),
        );
    }

    fn key_for_digest(
        namespace: &[u8; NAMESPACE_KEY_LEN],
        edition: &[u8; NAMESPACE_KEY_LEN],
    ) -> [u8; EDITION_KEY_BYTES] {
        let mut key = [0; EDITION_KEY_BYTES];
        Self::write_key_digests(&mut key, namespace, edition);
        key
    }

    fn write_key_digests(
        destination: &mut [u8; EDITION_KEY_BYTES],
        namespace: &[u8; NAMESPACE_KEY_LEN],
        edition: &[u8; NAMESPACE_KEY_LEN],
    ) {
        let (namespace_bytes, edition_bytes) = destination.split_at_mut(NAMESPACE_KEY_LEN);
        namespace_bytes.copy_from_slice(namespace);
        edition_bytes.copy_from_slice(edition);
    }

    pub(super) const fn key_workspace_bytes(original: Option<&[u8; EDITION_KEY_BYTES]>) -> usize {
        if original.is_some() {
            size_of::<&[u8; EDITION_KEY_BYTES]>()
        } else {
            EDITION_KEY_BYTES
        }
    }

    pub(super) fn with_lookup_key<T>(
        namespace: &[u8; NAMESPACE_KEY_LEN],
        edition: &[u8; NAMESPACE_KEY_LEN],
        original: Option<&[u8; EDITION_KEY_BYTES]>,
        lookup: impl FnOnce(&[u8; EDITION_KEY_BYTES]) -> T,
    ) -> T {
        match original {
            Some(key) => lookup(key),
            None => lookup(&Self::key_for_digest(namespace, edition)),
        }
    }

    /// Exact namespace and production identities from an immutable source key.
    ///
    /// # Errors
    /// The original key length differs from the complete two-digest shape.
    pub(crate) fn from_key(key: &[u8]) -> Result<Self, EditionKeyError> {
        let (namespace, edition) = Self::key_digests(key)?;
        Ok(Self {
            namespace: namespace_from_digest(namespace),
            edition: EditionIdentity::new(InputIdentity::from_digest(*edition)),
        })
    }

    /// Builds the owned location when its typed diagnostic needs it.
    pub(super) fn from_edition_digest(
        namespace: &NamespaceId,
        edition: &[u8; NAMESPACE_KEY_LEN],
    ) -> Self {
        Self::from_digests(namespace.identity_ref().digest(), edition)
    }

    pub(super) fn from_digests(
        namespace: &[u8; NAMESPACE_KEY_LEN],
        edition: &[u8; NAMESPACE_KEY_LEN],
    ) -> Self {
        Self {
            namespace: namespace_from_digest(namespace),
            edition: EditionIdentity::new(InputIdentity::from_digest(*edition)),
        }
    }

    /// Borrows both digests of the validated physical key shape.
    pub(super) fn key_digests(
        key: &[u8],
    ) -> Result<(&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]), EditionKeyError> {
        let key = key.try_into().map_err(|_| EditionKeyError::Length {
            actual: key.len(),
            expected: EDITION_KEY_BYTES,
        })?;
        Ok(Self::fixed_key_digests(key))
    }

    pub(super) fn fixed_key_digests(
        key: &[u8; EDITION_KEY_BYTES],
    ) -> (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]) {
        let parts: &[[u8; NAMESPACE_KEY_LEN]; 2] = zerocopy::transmute_ref!(key);
        let [namespace, edition] = parts;
        (namespace, edition)
    }
}

impl EditionLocation {
    /// Requires an original source key to name this namespace and production.
    pub(crate) fn require_key(&self, key: &[u8]) -> Result<(), EditionKeyError> {
        Self::require_key_for(&self.namespace, &self.edition, key)
    }

    pub(super) fn require_key_for(
        expected_namespace: &NamespaceId,
        expected_edition: &EditionIdentity,
        key: &[u8],
    ) -> Result<(), EditionKeyError> {
        Self::require_key_digest(
            expected_namespace.identity_ref().digest(),
            expected_edition.digest(),
            key,
        )
    }

    pub(super) fn require_key_digest(
        expected_namespace: &[u8; NAMESPACE_KEY_LEN],
        expected_edition: &[u8; NAMESPACE_KEY_LEN],
        key: &[u8],
    ) -> Result<(), EditionKeyError> {
        let (namespace, edition) = Self::key_digests(key)?;
        if namespace != expected_namespace {
            return Err(EditionKeyError::Namespace {
                expected: namespace_from_digest(expected_namespace),
                actual: namespace_from_digest(namespace),
            });
        }
        if edition != expected_edition {
            return Err(EditionKeyError::Edition {
                expected: EditionIdentity::new(InputIdentity::from_digest(*expected_edition)),
                actual: EditionIdentity::new(InputIdentity::from_digest(*edition)),
            });
        }
        Ok(())
    }
}

/// An immutable source key cannot identify its complete namespace and production owner.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EditionKeyError {
    #[error("immutable source key has {actual} bytes; expected {expected}")]
    Length { actual: usize, expected: usize },
    #[error("source namespace {actual:?} differs from {expected:?}")]
    Namespace {
        expected: NamespaceId,
        actual: NamespaceId,
    },
    #[error("source edition {actual:?} differs from {expected:?}")]
    Edition {
        expected: EditionIdentity,
        actual: EditionIdentity,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_keys_bind_both_identities_with_no_heap_allocation() {
        let source = EditionLocation {
            namespace: NamespaceId::new(InputIdentity::of_content(b"namespace")),
            edition: EditionIdentity::new(InputIdentity::of_content(b"complete production")),
        };
        let allocations = allocation_counter::measure(|| {
            let key = source.key();
            assert_eq!(EditionLocation::from_key(&key).unwrap(), source);
            assert_ne!(&key[..NAMESPACE_KEY_LEN], &key[NAMESPACE_KEY_LEN..]);
            for length in [0, NAMESPACE_KEY_LEN, EDITION_KEY_BYTES - 1] {
                assert!(matches!(
                    EditionLocation::from_key(&key[..length]),
                    Err(EditionKeyError::Length { actual, expected })
                        if actual == length && expected == EDITION_KEY_BYTES
                ));
            }
        });
        assert_eq!(allocations.count_total, 0);
    }
}
