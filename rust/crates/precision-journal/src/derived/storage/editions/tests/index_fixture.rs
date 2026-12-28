use precision_claims::{ClaimId, Element};
use precision_project_format::encode_identity;

use super::super::location::EditionLocation;

pub(crate) fn expected_keys(
    source: EditionLocation,
    claim: ClaimId,
    element: &Element,
) -> (Vec<u8>, Vec<u8>) {
    let mut owner = claim.digest().to_vec();
    owner.extend_from_slice(source.namespace.identity().digest());
    owner.extend_from_slice(source.edition.identity().digest());
    let encoded = encode_identity(element).unwrap();
    let mut index = u32::try_from(encoded.len()).unwrap().to_be_bytes().to_vec();
    index.extend_from_slice(&encoded);
    index.extend_from_slice(source.namespace.identity().digest());
    index.extend_from_slice(source.edition.identity().digest());
    index.extend_from_slice(claim.digest());
    (owner, index)
}

pub(crate) fn claim_item_key(source: EditionLocation, claim: ClaimId) -> Vec<u8> {
    let mut item = source.namespace.identity().digest().to_vec();
    item.extend_from_slice(source.edition.identity().digest());
    item.push(1);
    item.extend_from_slice(claim.digest());
    item
}

/// Frozen physical index lengths independent of the complete edition digest.
pub(crate) fn expected_index_bytes(element: &Element) -> u64 {
    const CLAIM_AND_SOURCE_BYTES: usize = 96;
    const ELEMENT_LENGTH_BYTES: usize = 4;
    let element = encode_identity(element).unwrap();
    (CLAIM_AND_SOURCE_BYTES + ELEMENT_LENGTH_BYTES + element.len() + CLAIM_AND_SOURCE_BYTES) as u64
}
