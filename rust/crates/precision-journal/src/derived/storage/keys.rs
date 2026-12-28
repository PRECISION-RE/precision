use precision_claims::{ClaimId, NamespaceId};

#[cfg(test)]
use super::RowKind;

/// Length of a namespace digest, which spells every namespace key and every namespace prefix.
pub(crate) const NAMESPACE_KEY_LEN: usize = 32;

/// Key of a namespace header row, which is the namespace digest.
pub(crate) fn namespace_key(namespace: NamespaceId) -> Vec<u8> {
    namespace.identity().digest().to_vec()
}

/// Prefix of every item row of one kind below one namespace.
#[cfg(test)]
pub(crate) fn kind_prefix(namespace: NamespaceId, kind: RowKind) -> Vec<u8> {
    let mut key = namespace_key(namespace);
    key.push(kind.tag());
    key
}

/// Key of an item row: namespace, kind, then the fixed-width item key.
#[cfg(test)]
pub(crate) fn item_key(namespace: NamespaceId, kind: RowKind, item: &[u8]) -> Vec<u8> {
    let mut key = kind_prefix(namespace, kind);
    key.extend_from_slice(item);
    key
}

/// Fixed-width big-endian ordinal of an item within its namespace and kind.
#[cfg(test)]
pub(crate) fn ordinal(index: usize) -> [u8; 8] {
    u64::try_from(index).unwrap_or(u64::MAX).to_be_bytes()
}

/// Key of a claim's owner row: the claim, then the namespace that owns it.
pub(crate) fn owner_key(claim: ClaimId, namespace: NamespaceId) -> Vec<u8> {
    let mut key = claim.digest().to_vec();
    key.extend_from_slice(namespace.identity().digest());
    key
}

/// Prefix of every element-index row of one element encoding.
///
/// The encoding is length-prefixed, so no encoding is a prefix of another encoding's index rows.
pub(crate) fn element_prefix(element: &[u8]) -> Vec<u8> {
    let length = u32::try_from(element.len()).unwrap_or(u32::MAX);
    let mut key = length.to_be_bytes().to_vec();
    key.extend_from_slice(element);
    key
}

/// Key of an element-index row: the element, then the namespace, then the claim.
#[cfg(test)]
pub(crate) fn element_key(element: &[u8], namespace: NamespaceId, claim: ClaimId) -> Vec<u8> {
    let mut key = element_prefix(element);
    key.extend_from_slice(namespace.identity().digest());
    key.extend_from_slice(claim.digest());
    key
}

/// Whether `key` identifies a logical control or a complete immutable production.
pub(crate) fn is_header_key(key: &[u8]) -> bool {
    super::editions::namespace_of_source_key(key).is_ok()
}

/// Whether `key` identifies one complete producing attestation.
pub(crate) fn is_attestation_key(key: &[u8]) -> bool {
    super::editions::location::EditionLocation::from_key(key).is_ok()
}

/// Whether `key` identifies a complete production, a known kind and its exact item suffix.
pub(crate) fn is_item_key(key: &[u8]) -> bool {
    use super::editions::item_key::EditionItemKey;
    use super::editions::location::{EDITION_KEY_BYTES, EditionLocation};
    let Some(source) = key
        .get(..EDITION_KEY_BYTES)
        .and_then(|prefix| EditionLocation::from_key(prefix).ok())
    else {
        return false;
    };
    EditionItemKey::read(key, source).is_ok()
}

/// Whether `key` identifies a claim and its complete immutable source.
pub(crate) fn is_owner_key(key: &[u8]) -> bool {
    super::editions::index_key::EditionIndexKey::read_owner(key).is_ok()
}

/// Whether `key` identifies a length-prefixed element, its complete source and claim.
pub(crate) fn is_element_key(key: &[u8]) -> bool {
    super::editions::index_key::EditionIndexKey::read_element(key).is_ok()
}

/// Exclusive end of the keys that start with `prefix`, `None` when no key can follow it.
pub(crate) fn prefix_end(prefix: &[u8]) -> Option<Vec<u8>> {
    let last = last_incrementable(prefix)?;
    let mut end = prefix.to_vec();
    let width = advance_prefix(&mut end, last)?.len();
    end.truncate(width);
    Some(end)
}

/// Reuses writable key storage while excluding the old prefix.
pub(super) fn prefix_end_in_place(prefix: &mut [u8]) -> Option<&[u8]> {
    let last = last_incrementable(prefix)?;
    advance_prefix(prefix, last)
}

fn last_incrementable(prefix: &[u8]) -> Option<usize> {
    prefix.iter().rposition(|byte| *byte != u8::MAX)
}

fn advance_prefix(prefix: &mut [u8], last: usize) -> Option<&[u8]> {
    let next = prefix.get_mut(..=last)?;
    let byte = next.last_mut()?;
    *byte = byte.checked_add(1)?;
    Some(next)
}
