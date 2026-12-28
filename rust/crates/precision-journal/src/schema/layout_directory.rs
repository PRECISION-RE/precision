use std::num::NonZeroU64;

use super::family_name::FamilyGeneration;
use super::family_state::FamilyState;
use super::layout_directory_error::LayoutDirectoryError;

/// Key of the layout selector in the journal state table: the store-level pointer to the generation that new
/// allocations target. It is the one store-level pointer the schema contract names; routing is per namespace.
pub(crate) const LAYOUT_SELECTOR_KEY: &[u8] = b"layout-selector";

/// Prefix of the family descriptor keys; the generation's eight big-endian bytes follow it.
const FAMILY_DESCRIPTOR_PREFIX: &[u8] = b"family-descriptor/";

/// Prefix of the namespace route keys; the namespace's own derived key follows it.
pub(crate) const NAMESPACE_ROUTE_PREFIX: &[u8] = b"namespace-route/";

/// Version byte of every layout record of this build.
const RECORD_VERSION: u8 = 1;

/// Bytes of an encoded generation: a big-endian `u64`, never zero.
const GENERATION_BYTES: usize = 8;

/// Bytes of the retained byte count a sealed descriptor carries: a big-endian `u64`.
const RETAINED_BYTES: usize = 8;

/// Splits a record into its version and body, refusing an empty record, an unknown version and any body of another
/// length than the one this version writes.
fn body_of(bytes: &[u8], body_len: usize) -> Result<&[u8], LayoutDirectoryError> {
    let Some((&version, body)) = bytes.split_first() else {
        return Err(LayoutDirectoryError::Empty);
    };
    if version != RECORD_VERSION {
        return Err(LayoutDirectoryError::UnknownVersion { version });
    }
    if body.len() != body_len {
        return Err(LayoutDirectoryError::Integrity { version });
    }
    Ok(body)
}

/// The generation spelled by eight big-endian bytes, or `None` for zero or any other length.
fn generation_of(bytes: &[u8]) -> Option<FamilyGeneration> {
    let number = <[u8; GENERATION_BYTES]>::try_from(bytes)
        .ok()
        .map(u64::from_be_bytes)?;
    NonZeroU64::new(number).map(FamilyGeneration::new)
}

/// The stored bytes of a record that holds one generation: the version, then the generation.
fn generation_record(generation: FamilyGeneration) -> [u8; 1 + GENERATION_BYTES] {
    let mut bytes = [0; 1 + GENERATION_BYTES];
    bytes[0] = RECORD_VERSION;
    bytes[1..].copy_from_slice(&generation.get().to_be_bytes());
    bytes
}

/// The generation a record holding one generation names, with a typed refusal for each failure.
fn decode_generation_record(bytes: &[u8]) -> Result<FamilyGeneration, LayoutDirectoryError> {
    let body = body_of(bytes, GENERATION_BYTES)?;
    generation_of(body).ok_or(LayoutDirectoryError::Integrity {
        version: RECORD_VERSION,
    })
}

/// What admission finds of the namespace routes of a store: the namespaces with no route, the routes that reach no
/// header, and the first route that does not decode or does not name the generation its namespace is stored in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RouteReview {
    /// Number of namespace headers of active families that have no route.
    pub(crate) missing: u64,
    /// Number of routes that name an inactive family or a family whose header table holds no header for them.
    pub(crate) dangling: u64,
    /// The first route refusal, when a route does not validate.
    pub(crate) refused: Option<LayoutDirectoryError>,
}

/// The store-level pointer to the generation new allocations target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayoutSelector {
    generation: FamilyGeneration,
}

impl LayoutSelector {
    /// The selector of a store whose only generation is the first.
    pub(crate) const fn first() -> Self {
        Self::of(FamilyGeneration::FIRST)
    }

    /// The selector that names `generation`.
    pub(crate) const fn of(generation: FamilyGeneration) -> Self {
        Self { generation }
    }

    /// The generation new allocations target.
    pub(crate) const fn generation(self) -> FamilyGeneration {
        self.generation
    }

    /// The exact stored bytes of this selector: the version, then the generation.
    pub(crate) fn encode(self) -> [u8; 1 + GENERATION_BYTES] {
        generation_record(self.generation)
    }

    /// The selector stored as `bytes`, with a distinct typed refusal for each failure.
    ///
    /// # Errors
    ///
    /// [`LayoutDirectoryError::Empty`], [`LayoutDirectoryError::UnknownVersion`], or
    /// [`LayoutDirectoryError::Integrity`] for a wrong length or a zero generation.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, LayoutDirectoryError> {
        Ok(Self {
            generation: decode_generation_record(bytes)?,
        })
    }
}

/// The generation a namespace's family rows are routed through. Written when the namespace is created and removed
/// with it; a route names one generation, so one namespace is never split between two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NamespaceRoute {
    generation: FamilyGeneration,
}

impl NamespaceRoute {
    /// The route of a namespace to `generation`.
    pub(crate) const fn of(generation: FamilyGeneration) -> Self {
        Self { generation }
    }

    /// The generation the namespace is routed through.
    pub(crate) const fn generation(self) -> FamilyGeneration {
        self.generation
    }

    /// The state key of the route of the namespace whose derived key is `namespace_key`.
    #[cfg(test)]
    pub(crate) fn key(namespace_key: &[u8]) -> Vec<u8> {
        NAMESPACE_ROUTE_PREFIX
            .iter()
            .copied()
            .chain(namespace_key.iter().copied())
            .collect()
    }

    /// The prefix every route key starts with: scanning it lists the active catalogue in namespace key order.
    pub(crate) const PREFIX: &'static [u8] = NAMESPACE_ROUTE_PREFIX;

    /// The namespace key a route key names, `None` for a key outside the route prefix.
    pub(crate) fn namespace_key_of(route_key: &[u8]) -> Option<&[u8]> {
        route_key.strip_prefix(NAMESPACE_ROUTE_PREFIX)
    }

    /// The exact stored bytes of this route: the version, then the generation.
    pub(crate) fn encode(self) -> [u8; 1 + GENERATION_BYTES] {
        generation_record(self.generation)
    }

    /// The route stored as `bytes`, with a distinct typed refusal for each failure.
    ///
    /// # Errors
    ///
    /// The same refusals as [`LayoutSelector::decode`].
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, LayoutDirectoryError> {
        Ok(Self {
            generation: decode_generation_record(bytes)?,
        })
    }

    /// The bytes of an encoded route, counted with its key in the derived accounting.
    pub(crate) const ENCODED_BYTES: u64 = 1 + GENERATION_BYTES as u64;
}

/// The descriptor of one family generation: its physical state. Its six table names are the exact spellings of
/// the one name grammar at its generation, so a descriptor never admits a name by its prefix alone.
///
/// A sealed descriptor also records the bytes its family held when it was sealed: the family is immutable from then
/// on, so the catalogue accounting keeps counting those bytes without reading the family again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FamilyDescriptor {
    generation: FamilyGeneration,
    state: FamilyState,
    retained_bytes: u64,
}

impl FamilyDescriptor {
    /// The descriptor of an active family of `generation`.
    pub(crate) const fn active(generation: FamilyGeneration) -> Self {
        Self {
            generation,
            state: FamilyState::Active,
            retained_bytes: 0,
        }
    }

    /// This descriptor with its family sealed while it holds `retained_bytes` of catalogue rows.
    pub(crate) const fn sealed(self, retained_bytes: u64) -> Self {
        Self {
            generation: self.generation,
            state: FamilyState::Sealed,
            retained_bytes,
        }
    }

    /// The bytes the family held when it was sealed, zero for an active family.
    pub(crate) const fn retained_bytes(self) -> u64 {
        self.retained_bytes
    }

    /// The generation this descriptor describes.
    pub(crate) const fn generation(self) -> FamilyGeneration {
        self.generation
    }

    /// The physical state of the family.
    pub(crate) const fn state(self) -> FamilyState {
        self.state
    }

    /// The state key of the descriptor of `generation`.
    pub(crate) fn key(generation: FamilyGeneration) -> Vec<u8> {
        FAMILY_DESCRIPTOR_PREFIX
            .iter()
            .copied()
            .chain(generation.get().to_be_bytes())
            .collect()
    }

    /// The prefix every descriptor key starts with: scanning it lists the family directory in generation order.
    pub(crate) const PREFIX: &'static [u8] = FAMILY_DESCRIPTOR_PREFIX;

    /// The generation a descriptor key spells, `None` for a key that is not a descriptor key.
    pub(crate) fn generation_of_key(key: &[u8]) -> Option<FamilyGeneration> {
        key.strip_prefix(FAMILY_DESCRIPTOR_PREFIX)
            .and_then(generation_of)
    }

    /// The exact stored bytes of this descriptor: the version, the state, the generation, and for a sealed family
    /// the bytes it held, as eight big-endian bytes.
    pub(crate) fn encode(self) -> Vec<u8> {
        let mut bytes = vec![RECORD_VERSION, self.state.byte()];
        bytes.extend_from_slice(&self.generation.get().to_be_bytes());
        if self.state == FamilyState::Sealed {
            bytes.extend_from_slice(&self.retained_bytes.to_be_bytes());
        }
        bytes
    }

    /// The descriptor stored as `bytes` under the key of `expected`, with a distinct typed refusal for each failure.
    ///
    /// # Errors
    ///
    /// The same refusals as [`LayoutSelector::decode`], and [`LayoutDirectoryError::Integrity`] for a state byte
    /// that is neither active nor sealed or a generation other than the key's.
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
        let Some((&state_byte, body)) = body.split_first() else {
            return Err(integrity);
        };
        let Some(state) = FamilyState::of_byte(state_byte) else {
            return Err(integrity);
        };
        let Some((generation, retained)) = body.split_at_checked(GENERATION_BYTES) else {
            return Err(integrity);
        };
        let retained_bytes = match state {
            FamilyState::Active if retained.is_empty() => 0,
            FamilyState::Sealed => <[u8; RETAINED_BYTES]>::try_from(retained)
                .map(u64::from_be_bytes)
                .map_err(|_| integrity)?,
            FamilyState::Active => return Err(integrity),
        };
        match generation_of(generation) {
            Some(generation) if generation == expected => Ok(Self {
                generation,
                state,
                retained_bytes,
            }),
            _ => Err(integrity),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FamilyDescriptor, FamilyState, LayoutDirectoryError, LayoutSelector, NamespaceRoute,
    };
    use crate::schema::FamilyGeneration;
    use std::num::NonZeroU64;

    fn generation(number: u64) -> FamilyGeneration {
        FamilyGeneration::new(NonZeroU64::new(number).unwrap())
    }

    #[test]
    fn the_first_selector_is_pinned_to_its_bytes() {
        let mut expected = vec![1];
        expected.extend_from_slice(&1u64.to_be_bytes());
        assert_eq!(LayoutSelector::first().encode().to_vec(), expected);
    }

    #[test]
    fn an_encoded_selector_decodes_to_itself_and_a_zero_generation_is_refused() {
        let selector = LayoutSelector::first();
        assert_eq!(LayoutSelector::decode(&selector.encode()), Ok(selector));
        let mut zero = selector.encode();
        zero[1..].copy_from_slice(&0u64.to_be_bytes());
        assert_eq!(
            LayoutSelector::decode(&zero),
            Err(LayoutDirectoryError::Integrity { version: 1 })
        );
    }

    #[test]
    fn a_namespace_route_is_pinned_under_its_prefix_and_round_trips() {
        let route = NamespaceRoute::of(FamilyGeneration::FIRST);
        assert_eq!(NamespaceRoute::decode(&route.encode()), Ok(route));
        assert_eq!(route.generation(), FamilyGeneration::FIRST);
        let mut expected_bytes = vec![1];
        expected_bytes.extend_from_slice(&1u64.to_be_bytes());
        assert_eq!(route.encode().to_vec(), expected_bytes);
        assert_eq!(
            NamespaceRoute::key(b"ns"),
            b"namespace-route/ns".to_vec(),
            "the route key is the prefix followed by the namespace key"
        );
    }

    #[test]
    fn the_first_descriptor_is_pinned_to_its_bytes_and_key() {
        assert_eq!(
            FamilyDescriptor::active(FamilyGeneration::FIRST).encode(),
            [1, 1, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        let mut key = b"family-descriptor/".to_vec();
        key.extend_from_slice(&1u64.to_be_bytes());
        assert_eq!(FamilyDescriptor::key(FamilyGeneration::FIRST), key);
    }

    #[test]
    fn a_sealed_descriptor_is_pinned_to_its_bytes_and_round_trips() {
        let sealed = FamilyDescriptor::active(generation(3)).sealed(517);
        assert_eq!(sealed.state(), FamilyState::Sealed);
        assert_eq!(sealed.generation(), generation(3));
        assert_eq!(sealed.retained_bytes(), 517);
        let mut expected = vec![1, 2];
        expected.extend_from_slice(&3u64.to_be_bytes());
        expected.extend_from_slice(&517u64.to_be_bytes());
        assert_eq!(sealed.encode(), expected);
        assert_eq!(
            FamilyDescriptor::decode(&sealed.encode(), generation(3)),
            Ok(sealed)
        );
        assert_ne!(
            sealed.encode(),
            FamilyDescriptor::active(generation(3)).encode(),
            "the state is part of the stored bytes"
        );
    }

    #[test]
    fn a_descriptor_key_spells_its_generation_and_no_other_key_does() {
        let key = FamilyDescriptor::key(generation(9));
        assert!(key.starts_with(FamilyDescriptor::PREFIX));
        assert_eq!(
            FamilyDescriptor::generation_of_key(&key),
            Some(generation(9))
        );
        assert_eq!(
            FamilyDescriptor::generation_of_key(b"layout-selector"),
            None
        );
        let mut zero = FamilyDescriptor::PREFIX.to_vec();
        zero.extend_from_slice(&0u64.to_be_bytes());
        assert_eq!(
            FamilyDescriptor::generation_of_key(&zero),
            None,
            "generation zero names no family"
        );
        assert_eq!(
            FamilyDescriptor::generation_of_key(&key[..key.len() - 1]),
            None,
            "a short key names no family"
        );
    }

    #[test]
    fn a_descriptor_decodes_only_under_its_own_generation() {
        let descriptor = FamilyDescriptor::active(generation(3));
        assert_eq!(
            FamilyDescriptor::decode(&descriptor.encode(), generation(3)),
            Ok(descriptor)
        );
        assert_eq!(
            FamilyDescriptor::decode(&descriptor.encode(), generation(2)),
            Err(LayoutDirectoryError::Integrity { version: 1 }),
            "a descriptor stored under another generation's key is an integrity failure"
        );
    }

    #[test]
    fn a_descriptor_that_does_not_validate_is_refused_with_its_cause() {
        let first = FamilyDescriptor::active(FamilyGeneration::FIRST);
        let mut unknown_version = first.encode();
        unknown_version[0] = 9;
        assert_eq!(
            FamilyDescriptor::decode(&first.encode(), FamilyGeneration::FIRST),
            Ok(first)
        );
        assert_eq!(
            FamilyDescriptor::decode(&unknown_version, FamilyGeneration::FIRST),
            Err(LayoutDirectoryError::UnknownVersion { version: 9 })
        );
        let mut unknown_state = first.encode();
        unknown_state[1] = 3;
        assert_eq!(
            FamilyDescriptor::decode(&unknown_state, FamilyGeneration::FIRST),
            Err(LayoutDirectoryError::Integrity { version: 1 }),
            "a state byte that is neither active nor sealed does not validate"
        );
        assert_eq!(
            FamilyDescriptor::decode(&first.encode()[..9], FamilyGeneration::FIRST),
            Err(LayoutDirectoryError::Integrity { version: 1 })
        );
        let sealed = first.sealed(9).encode();
        for refused in [
            sealed[..sealed.len() - 1].to_vec(),
            [sealed.as_slice(), &[0]].concat(),
        ] {
            assert_eq!(
                FamilyDescriptor::decode(&refused, FamilyGeneration::FIRST),
                Err(LayoutDirectoryError::Integrity { version: 1 }),
                "a sealed descriptor carries exactly its eight retained bytes"
            );
        }
        let mut active_with_bytes = first.encode();
        active_with_bytes.extend_from_slice(&9u64.to_be_bytes());
        assert_eq!(
            FamilyDescriptor::decode(&active_with_bytes, FamilyGeneration::FIRST),
            Err(LayoutDirectoryError::Integrity { version: 1 }),
            "an active descriptor carries no retained bytes"
        );
        assert_eq!(
            FamilyDescriptor::decode(&[], FamilyGeneration::FIRST),
            Err(LayoutDirectoryError::Empty)
        );
    }
}
