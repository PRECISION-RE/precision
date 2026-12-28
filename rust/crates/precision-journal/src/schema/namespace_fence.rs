use std::num::NonZeroU64;

use super::family_name::FamilyGeneration;
use super::layout_directory_error::LayoutDirectoryError;

/// Prefix of the namespace fence keys in the journal state table; the namespace's derived key and the generation of
/// the family that holds the fenced rows follow it.
const NAMESPACE_FENCE_PREFIX: &[u8] = b"namespace-fence/";

/// Version byte of a namespace fence record.
const RECORD_VERSION: u8 = 1;

/// Bytes of one encoded counter inside a record.
const COUNTER_BYTES: usize = 8;

/// Bytes of the namespace digest that opens a fence key's body.
const NAMESPACE_KEY_BYTES: usize = 32;

/// The raw rows of one namespace that a family keeps but no route reaches.
///
/// A fence is written when the rows of a namespace are provably its own and provably damaged: its route is
/// withdrawn, its rows stay in the family exactly as they were, and the readers skip them. The counts let the
/// catalogue accounting keep reconciling the family's tables, whose row totals still include the fenced rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NamespaceFence {
    generation: FamilyGeneration,
    header_bytes: u64,
    items: u64,
    owners: u64,
    elements: u64,
}

impl NamespaceFence {
    /// Bytes of a complete fence key.
    pub(crate) const KEY_BYTES: usize =
        NAMESPACE_FENCE_PREFIX.len() + NAMESPACE_KEY_BYTES + COUNTER_BYTES;

    /// The fence of the rows `generation` holds for a namespace: its header row's key and value bytes and its item,
    /// owner and element row counts.
    pub(crate) const fn of(
        generation: FamilyGeneration,
        header_bytes: u64,
        items: u64,
        owners: u64,
        elements: u64,
    ) -> Self {
        Self {
            generation,
            header_bytes,
            items,
            owners,
            elements,
        }
    }

    /// Bytes of the fenced header row, key and value.
    pub(crate) const fn header_bytes(self) -> u64 {
        self.header_bytes
    }

    /// Fenced item rows.
    pub(crate) const fn items(self) -> u64 {
        self.items
    }

    /// Fenced owner index rows.
    pub(crate) const fn owners(self) -> u64 {
        self.owners
    }

    /// Fenced element index rows.
    pub(crate) const fn elements(self) -> u64 {
        self.elements
    }

    /// The prefix every fence key starts with: scanning it lists every fenced namespace of every family.
    pub(crate) const PREFIX: &'static [u8] = NAMESPACE_FENCE_PREFIX;

    /// The state key of the fence of the namespace whose derived key is `namespace_key` in `generation`.
    #[cfg(test)]
    pub(crate) fn key(namespace_key: &[u8], generation: FamilyGeneration) -> Vec<u8> {
        let mut key = vec![0; NAMESPACE_FENCE_PREFIX.len() + namespace_key.len() + COUNTER_BYTES];
        Self::fill_key(&mut key, namespace_key, generation);
        key
    }

    /// Fixed key for an actual namespace identity.
    pub(crate) fn key_array(
        namespace_key: &[u8; NAMESPACE_KEY_BYTES],
        generation: FamilyGeneration,
    ) -> [u8; Self::KEY_BYTES] {
        let mut key = [0; Self::KEY_BYTES];
        Self::fill_key(&mut key, namespace_key, generation);
        key
    }

    fn fill_key(key: &mut [u8], namespace_key: &[u8], generation: FamilyGeneration) {
        let (prefix, rest) = key.split_at_mut(NAMESPACE_FENCE_PREFIX.len());
        let (namespace, suffix) = rest.split_at_mut(namespace_key.len());
        prefix.copy_from_slice(NAMESPACE_FENCE_PREFIX);
        namespace.copy_from_slice(namespace_key);
        suffix.copy_from_slice(&generation.get().to_be_bytes());
    }

    /// The namespace key and the generation a fence key spells, `None` for any other key.
    pub(crate) fn parts_of_key(key: &[u8]) -> Option<(&[u8], FamilyGeneration)> {
        let body = key.strip_prefix(NAMESPACE_FENCE_PREFIX)?;
        let (namespace, generation) = body.split_at_checked(NAMESPACE_KEY_BYTES)?;
        let number = <[u8; COUNTER_BYTES]>::try_from(generation)
            .ok()
            .map(u64::from_be_bytes)?;
        Some((namespace, FamilyGeneration::new(NonZeroU64::new(number)?)))
    }

    /// The exact stored bytes of this fence: the version, the generation, then the four counters.
    pub(crate) fn encode(self) -> Vec<u8> {
        let mut bytes = vec![RECORD_VERSION];
        bytes.extend_from_slice(&self.generation.get().to_be_bytes());
        for counter in [self.header_bytes, self.items, self.owners, self.elements] {
            bytes.extend_from_slice(&counter.to_be_bytes());
        }
        bytes
    }

    /// The fence stored as `bytes` under the key of `expected`, with a distinct typed refusal for each failure.
    ///
    /// # Errors
    ///
    /// [`LayoutDirectoryError::Empty`], [`LayoutDirectoryError::UnknownVersion`], and
    /// [`LayoutDirectoryError::Integrity`] for a wrong length or a generation other than the key's.
    pub(crate) fn decode(
        bytes: &[u8],
        expected: FamilyGeneration,
    ) -> Result<Self, LayoutDirectoryError> {
        let integrity = LayoutDirectoryError::Integrity {
            version: RECORD_VERSION,
        };
        let Some((&version, body)) = bytes.split_first() else {
            return Err(LayoutDirectoryError::Empty);
        };
        if version != RECORD_VERSION {
            return Err(LayoutDirectoryError::UnknownVersion { version });
        }
        let (numbers, trailing) = body.as_chunks::<COUNTER_BYTES>();
        let [generation, header_bytes, items, owners, elements] = numbers else {
            return Err(integrity);
        };
        if !trailing.is_empty() || u64::from_be_bytes(*generation) != expected.get() {
            return Err(integrity);
        }
        Ok(Self {
            generation: expected,
            header_bytes: u64::from_be_bytes(*header_bytes),
            items: u64::from_be_bytes(*items),
            owners: u64::from_be_bytes(*owners),
            elements: u64::from_be_bytes(*elements),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{LayoutDirectoryError, NamespaceFence};
    use crate::schema::FamilyGeneration;
    use std::num::NonZeroU64;

    fn generation(number: u64) -> FamilyGeneration {
        FamilyGeneration::new(NonZeroU64::new(number).unwrap())
    }

    #[test]
    fn a_fence_is_pinned_to_its_bytes_and_round_trips() {
        let fence = NamespaceFence::of(generation(2), 70, 3, 2, 1);
        let mut expected = vec![1];
        for number in [2u64, 70, 3, 2, 1] {
            expected.extend_from_slice(&number.to_be_bytes());
        }
        assert_eq!(fence.encode(), expected);
        assert_eq!(NamespaceFence::decode(&expected, generation(2)), Ok(fence));
        assert_eq!(
            (
                fence.header_bytes(),
                fence.items(),
                fence.owners(),
                fence.elements()
            ),
            (70, 3, 2, 1)
        );
    }

    #[test]
    fn a_key_spells_its_namespace_and_generation_and_no_other_key_does() {
        let key = NamespaceFence::key(&[7; 32], generation(5));
        assert_eq!(
            key.as_slice(),
            NamespaceFence::key_array(&[7; 32], generation(5))
        );
        assert!(key.starts_with(NamespaceFence::PREFIX));
        assert_eq!(
            NamespaceFence::parts_of_key(&key),
            Some((&[7; 32][..], generation(5)))
        );
        assert_eq!(NamespaceFence::parts_of_key(&key[..key.len() - 1]), None);
        let mut zero = NamespaceFence::key(&[7; 32], generation(5));
        let end = zero.len();
        zero[end - 8..].copy_from_slice(&0u64.to_be_bytes());
        assert_eq!(NamespaceFence::parts_of_key(&zero), None);
        assert_eq!(NamespaceFence::parts_of_key(b"layout-selector"), None);
    }

    #[test]
    fn a_fence_that_does_not_validate_is_refused_with_its_cause() {
        let integrity = Err(LayoutDirectoryError::Integrity { version: 1 });
        let fence = NamespaceFence::of(generation(2), 1, 1, 1, 1);
        assert_eq!(
            NamespaceFence::decode(&[], generation(2)),
            Err(LayoutDirectoryError::Empty)
        );
        let mut unknown_version = fence.encode();
        unknown_version[0] = 9;
        assert_eq!(
            NamespaceFence::decode(&unknown_version, generation(2)),
            Err(LayoutDirectoryError::UnknownVersion { version: 9 })
        );
        assert_eq!(
            NamespaceFence::decode(&fence.encode()[..40], generation(2)),
            integrity
        );
        assert_eq!(
            NamespaceFence::decode(&fence.encode(), generation(3)),
            integrity,
            "a fence stored under another generation's key is an integrity failure"
        );
    }
}
