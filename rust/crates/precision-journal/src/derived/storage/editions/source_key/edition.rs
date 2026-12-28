use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use super::super::super::keys::NAMESPACE_KEY_LEN;
use super::super::location::{EDITION_KEY_BYTES, EditionKeyError, EditionLocation};

/// A source selected by its logical location or exact original physical prefix.
#[derive(Clone, Copy, Debug)]
pub(in crate::derived::storage::editions) enum EditionSourceKey<'source> {
    Location(&'source EditionLocation),
    Original(&'source [u8; EDITION_KEY_BYTES]),
}

impl<'source> EditionSourceKey<'source> {
    #[expect(
        clippy::expect_used,
        reason = "an original prefix has the fixed length of two digests"
    )]
    fn digests(
        self,
    ) -> (
        &'source [u8; NAMESPACE_KEY_LEN],
        &'source [u8; NAMESPACE_KEY_LEN],
    ) {
        match self {
            Self::Location(location) => (
                location.namespace.identity_ref().digest(),
                location.edition.digest(),
            ),
            Self::Original(prefix) => (
                prefix
                    .first_chunk()
                    .expect("the source prefix starts with its namespace"),
                prefix
                    .last_chunk()
                    .expect("the source prefix ends with its edition"),
            ),
        }
    }

    pub(in crate::derived::storage::editions) fn namespace_digest(
        self,
    ) -> &'source [u8; NAMESPACE_KEY_LEN] {
        self.digests().0
    }

    pub(in crate::derived::storage::editions) fn namespace(self) -> NamespaceId {
        NamespaceId::new(InputIdentity::from_digest(*self.namespace_digest()))
    }

    pub(in crate::derived::storage::editions) fn edition(self) -> InputIdentity {
        InputIdentity::from_digest(*self.digests().1)
    }

    pub(in crate::derived::storage::editions) fn matches(
        self,
        candidate: EditionSourceKey<'_>,
    ) -> bool {
        self.digests() == candidate.digests()
    }

    pub(in crate::derived::storage::editions) fn require_key(
        self,
        key: &[u8],
    ) -> Result<(), EditionKeyError> {
        let (namespace, edition) = self.digests();
        EditionLocation::require_key_digest(namespace, edition, key)
    }

    pub(in crate::derived::storage::editions) const fn key_storage_bytes(self) -> usize {
        match self {
            Self::Location(_) => EDITION_KEY_BYTES,
            Self::Original(_) => size_of::<&[u8; EDITION_KEY_BYTES]>(),
        }
    }

    pub(in crate::derived::storage::editions) fn with_key<T>(
        self,
        consume: impl FnOnce(&[u8; EDITION_KEY_BYTES]) -> T,
    ) -> T {
        match self {
            Self::Location(location) => consume(&location.key()),
            Self::Original(prefix) => consume(prefix),
        }
    }

    pub(in crate::derived::storage::editions) fn write_key(
        self,
        destination: &mut [u8; EDITION_KEY_BYTES],
    ) {
        match self {
            Self::Location(location) => location.write_key(destination),
            Self::Original(prefix) => destination.copy_from_slice(prefix),
        }
    }
}
