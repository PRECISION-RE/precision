use precision_binary_model::{InputIdentity, InputIdentityHasher};
use precision_claims::NamespaceId;

use super::super::identity::EditionIdentity;
use super::*;
use crate::derived::storage::namespace_rows::content_digest;

const KINDS: [RowKind; 6] = [
    RowKind::Claim,
    RowKind::Read,
    RowKind::Reference,
    RowKind::ReturnRead,
    RowKind::ReturnQuery,
    RowKind::Refusal,
];

#[test]
fn every_ordinal_kind_requires_exact_sequence_before_source_validation() {
    use crate::derived::storage::stored_row::validate_ordinal_in;
    use crate::derived::tests::support::ordinal_rows;
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;

    let location = source(b"ordinal source");
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for (kind, bytes) in ordinal_rows() {
        for actual in [0_u64, 1, 255, u64::MAX] {
            let key = EditionItemKeyBytes::new(location, kind, &actual.to_be_bytes()).unwrap();
            let item = EditionItemKey::read(key.as_slice(), location).unwrap();
            item.require_ordinal(actual).unwrap();
            let expected = actual.wrapping_add(1);
            assert!(matches!(item.require_ordinal(expected),
                Err(EditionItemKeyError::Ordinal { kind: got_kind, expected: got_expected, actual: got_actual })
                    if got_kind == kind && got_expected == expected && got_actual == actual));
            assert!(matches!(
                validate_ordinal_in(item.kind(), &bytes, &memory).unwrap(),
                std::ops::ControlFlow::Continue(())
            ));
            assert_eq!(memory.retained_bytes(), 32);
        }
    }
    let claim = EditionItemKeyBytes::new(location, RowKind::Claim, &[0; 32]).unwrap();
    assert!(matches!(
        EditionItemKey::read(claim.as_slice(), location)
            .unwrap()
            .require_ordinal(0),
        Err(EditionItemKeyError::OrdinalKind {
            kind: RowKind::Claim
        })
    ));
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn source(name: &[u8]) -> EditionLocation {
    EditionLocation {
        namespace: NamespaceId::new(InputIdentity::of_content(b"logical namespace")),
        edition: EditionIdentity::new(InputIdentity::of_content(name)),
    }
}

#[test]
fn every_kind_hashes_the_exact_original_logical_frame_without_copying_values() {
    let first = source(b"first producing binding");
    let refreshed = source(b"refreshed producing binding");
    let mut rows = Vec::new();
    for kind in KINDS {
        for ordinal in [0_u64, 1, 255, u64::MAX] {
            let suffix = if kind == RowKind::Claim {
                let mut digest = [0; NAMESPACE_KEY_LEN];
                digest[NAMESPACE_KEY_LEN - std::mem::size_of::<u64>()..]
                    .copy_from_slice(&ordinal.to_be_bytes());
                digest.to_vec()
            } else {
                ordinal.to_be_bytes().to_vec()
            };
            let mut value = b"\0original\xffvalue\"\\\n".to_vec();
            value.push(kind.tag());
            value.extend_from_slice(&ordinal.to_le_bytes());
            rows.push((kind, suffix, value));
        }
    }
    let logical: Vec<_> = rows
        .iter()
        .map(|(kind, suffix, value)| {
            let mut key = first.namespace.identity().digest().to_vec();
            key.push(match kind {
                RowKind::Claim => 1,
                RowKind::Read => 2,
                RowKind::Reference => 3,
                RowKind::ReturnRead => 4,
                RowKind::ReturnQuery => 5,
                RowKind::Refusal => 6,
            });
            key.extend_from_slice(suffix);
            assert_eq!(key.len(), 32 + 1 + suffix.len());
            (key, value.as_slice())
        })
        .collect();
    let mut original_frame = InputIdentityHasher::new();
    for (key, value) in &logical {
        original_frame.update(&(key.len() as u64).to_be_bytes());
        original_frame.update(key);
        original_frame.update(&(value.len() as u64).to_be_bytes());
        original_frame.update(value);
    }
    let expected = original_frame.finish();
    assert_eq!(
        content_digest(logical.iter().map(|(key, value)| (key.as_slice(), *value))),
        expected
    );
    let allocations = allocation_counter::measure(|| {
        for location in [first, refreshed] {
            let mut digest = RowsDigest::new();
            for (kind, suffix, value) in &rows {
                let key = EditionItemKeyBytes::new(location, *kind, suffix).unwrap();
                assert_eq!(key.as_slice().len(), EDITION_KEY_BYTES + 1 + suffix.len());
                let item = EditionItemKey::read(key.as_slice(), location).unwrap();
                assert_eq!(item.kind(), *kind);
                assert_eq!(item.suffix(), suffix);
                assert_eq!(
                    item.suffix().as_ptr(),
                    key.as_slice()[ITEM_PREFIX_BYTES..].as_ptr()
                );
                update_item_digest(
                    location.namespace.identity_ref().digest(),
                    key.as_slice(),
                    &mut digest,
                    value,
                );
            }
            assert_eq!(digest.finish(), expected);
        }
    });
    assert_eq!(allocations.count_total, 0, "{allocations:?}");
    let mut reversed = RowsDigest::new();
    for (kind, suffix, value) in rows.iter().rev() {
        let key = EditionItemKeyBytes::new(first, *kind, suffix).unwrap();
        EditionItemKey::read(key.as_slice(), first).unwrap();
        update_item_digest(
            first.namespace.identity_ref().digest(),
            key.as_slice(),
            &mut reversed,
            value,
        );
    }
    assert_ne!(reversed.finish(), expected);
    let mut physical = RowsDigest::new();
    for (kind, suffix, value) in &rows {
        let key = EditionItemKeyBytes::new(first, *kind, suffix).unwrap();
        physical.update(key.as_slice(), value);
    }
    assert_ne!(physical.finish(), expected);
}

#[test]
fn complete_source_and_exact_suffix_shape_are_required_before_logical_hashing() {
    let location = source(b"expected");
    let foreign = source(b"foreign producing binding");
    let foreign_namespace = EditionLocation {
        namespace: NamespaceId::new(InputIdentity::of_content(b"other namespace")),
        ..location
    };
    for kind in KINDS {
        let suffix = vec![7; kind.item_width()];
        let key = EditionItemKeyBytes::new(location, kind, &suffix).unwrap();
        assert!(matches!(EditionItemKey::read(key.as_slice(), foreign),
            Err(EditionItemKeyError::Source(EditionKeyError::Edition { expected, actual }))
                if expected == foreign.edition && actual == location.edition));
        assert!(
            matches!(EditionItemKey::read(key.as_slice(), foreign_namespace),
            Err(EditionItemKeyError::Source(EditionKeyError::Namespace { expected, actual }))
                if expected == foreign_namespace.namespace && actual == location.namespace)
        );
        for length in [
            0,
            NAMESPACE_KEY_LEN,
            EDITION_KEY_BYTES,
            key.as_slice().len() - 1,
        ] {
            assert!(
                matches!(EditionItemKey::read(&key.as_slice()[..length], location),
                Err(EditionItemKeyError::Length { actual, .. }) if actual == length)
            );
        }
        let mut trailing = key.as_slice().to_vec();
        trailing.push(0);
        assert!(matches!(EditionItemKey::read(&trailing, location),
            Err(EditionItemKeyError::Length { actual, expected })
                if actual == trailing.len() && expected == key.as_slice().len()));
        let mut unknown = key.as_slice().to_vec();
        unknown[EDITION_KEY_BYTES] = 0;
        assert!(matches!(
            EditionItemKey::read(&unknown, location),
            Err(EditionItemKeyError::Kind { tag: 0 })
        ));
        assert!(
            matches!(EditionItemKeyBytes::new(location, kind, &suffix[..suffix.len() - 1]),
            Err(EditionItemKeyError::SuffixLength { kind: actual_kind, actual, expected })
                if actual_kind == kind && actual + 1 == expected && expected == suffix.len())
        );
    }
}
