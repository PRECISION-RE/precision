//! Prefix-free composite keys: a prefix scan for one namespace, kind or element never yields another's rows.

mod initialization;

use precision_binary_model::InputIdentity;
use precision_claims::{ClaimId, NamespaceId};

use super::RowKind;
use super::keys;

fn namespace(content: &[u8]) -> NamespaceId {
    NamespaceId::new(InputIdentity::of_content(content))
}

fn claim(content: &[u8]) -> ClaimId {
    ClaimId::from_digest(*InputIdentity::of_content(content).digest())
}

#[test]
fn an_item_prefix_of_one_namespace_and_kind_never_matches_another() {
    let first = namespace(b"first");
    let second = namespace(b"second");
    let item = keys::item_key(first, RowKind::Claim, claim(b"claim").digest());
    assert!(item.starts_with(&keys::kind_prefix(first, RowKind::Claim)));
    assert!(!item.starts_with(&keys::kind_prefix(second, RowKind::Claim)));
    assert!(!item.starts_with(&keys::kind_prefix(first, RowKind::Read)));
    assert!(!item.starts_with(&keys::namespace_key(second)));
}

#[test]
fn an_element_prefix_never_matches_an_encoding_that_extends_it() {
    let short = keys::element_prefix(&[1, 2]);
    let same = keys::element_key(&[1, 2], namespace(b"owner"), claim(b"claim"));
    let extending = keys::element_key(&[1, 2, 3], namespace(b"owner"), claim(b"claim"));
    assert!(same.starts_with(&short));
    assert!(!extending.starts_with(&short));
}

#[test]
fn ordinals_sort_in_index_order_and_end_exactly_the_prefix() {
    assert!(keys::ordinal(9) < keys::ordinal(10));
    assert_eq!(keys::prefix_end(&[1, 0xff]), Some(vec![2]));
    assert_eq!(keys::prefix_end(&[0xff, 0xff]), None);
}

#[test]
fn every_row_kind_has_its_own_tag() {
    let tags = [
        RowKind::Claim,
        RowKind::Read,
        RowKind::Reference,
        RowKind::ReturnRead,
        RowKind::ReturnQuery,
        RowKind::Refusal,
    ]
    .map(RowKind::tag);
    assert!(tags.windows(2).all(|pair| pair[0] < pair[1]));
}
