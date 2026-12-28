use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use super::super::identity::EditionIdentity;
use super::*;

fn fixture() -> (EditionLocation, ClaimId, Vec<u8>, Vec<u8>, Vec<u8>) {
    let source = EditionLocation {
        namespace: NamespaceId::new(InputIdentity::of_content(b"namespace")),
        edition: EditionIdentity::new(InputIdentity::of_content(b"complete production")),
    };
    let claim = ClaimId::from_digest([3; 32]);
    let element = b"\0arbitrary original encoded element\xff".to_vec();
    let mut owner = claim.digest().to_vec();
    owner.extend_from_slice(source.namespace.identity().digest());
    owner.extend_from_slice(source.edition.identity().digest());
    let mut index = u32::try_from(element.len()).unwrap().to_be_bytes().to_vec();
    index.extend_from_slice(&element);
    index.extend_from_slice(source.namespace.identity().digest());
    index.extend_from_slice(source.edition.identity().digest());
    index.extend_from_slice(claim.digest());
    (source, claim, element, owner, index)
}

#[test]
fn both_index_directions_preserve_lookup_prefixes_and_bind_complete_sources_without_copying() {
    let (source, claim, element, owner, index) = fixture();
    assert_eq!(&owner[..32], claim.digest());
    assert_eq!(
        &index[..4],
        &u32::try_from(element.len()).unwrap().to_be_bytes()
    );
    assert_eq!(&index[4..4 + element.len()], &element);
    let allocations = allocation_counter::measure(|| {
        let owner_key =
            EditionIndexKey::owner(&owner, EditionSourceKey::Location(&source)).unwrap();
        let element_key =
            EditionIndexKey::element(&index, EditionSourceKey::Location(&source), &element)
                .unwrap();
        for key in [&owner_key, &element_key] {
            key.require_claim(claim).unwrap();
            assert_eq!(key.claim(), claim.digest());
        }
        assert_eq!(owner_key.claim().as_ptr(), owner.as_ptr());
        assert_eq!(
            element_key.claim().as_ptr(),
            index[index.len() - 32..].as_ptr()
        );
        let (owner_source, owner_key) = EditionIndexKey::read_owner(&owner).unwrap();
        let (element_source, element_key, original_element) =
            EditionIndexKey::read_element(&index).unwrap();
        assert_eq!(owner_source, source);
        assert_eq!(element_source, source);
        owner_key.require_claim(claim).unwrap();
        element_key.require_claim(claim).unwrap();
        assert_eq!(original_element, element);
        assert_eq!(original_element.as_ptr(), index[4..].as_ptr());
        assert_eq!(
            EditionIndexKey::owner_namespace_key(&owner).unwrap(),
            source.namespace.identity().digest()
        );
        assert_eq!(
            EditionIndexKey::element_namespace_key(&index).unwrap(),
            source.namespace.identity().digest()
        );
        assert_eq!(
            EditionIndexKey::owner_namespace_key(&owner)
                .unwrap()
                .as_ptr(),
            owner[32..].as_ptr()
        );
        assert_eq!(
            EditionIndexKey::element_namespace_key(&index)
                .unwrap()
                .as_ptr(),
            index[4 + element.len()..].as_ptr()
        );
    });
    assert_eq!(allocations.count_total, 0, "{allocations:?}");
}

#[test]
fn wrong_index_source_element_claim_and_shape_have_distinct_typed_causes() {
    let (source, claim, element, owner, index) = fixture();
    let foreign_edition = EditionLocation {
        edition: EditionIdentity::new(InputIdentity::of_content(b"same content other production")),
        ..source
    };
    let foreign_namespace = EditionLocation {
        namespace: NamespaceId::new(InputIdentity::of_content(b"another namespace")),
        ..source
    };
    for result in [
        EditionIndexKey::owner(&owner, EditionSourceKey::Location(&foreign_edition)),
        EditionIndexKey::element(
            &index,
            EditionSourceKey::Location(&foreign_edition),
            &element,
        ),
    ] {
        assert!(
            matches!(result, Err(EditionIndexKeyError::Source(EditionKeyError::Edition {
            expected, actual
        })) if expected == foreign_edition.edition && actual == source.edition)
        );
    }
    for result in [
        EditionIndexKey::owner(&owner, EditionSourceKey::Location(&foreign_namespace)),
        EditionIndexKey::element(
            &index,
            EditionSourceKey::Location(&foreign_namespace),
            &element,
        ),
    ] {
        assert!(
            matches!(result, Err(EditionIndexKeyError::Source(EditionKeyError::Namespace {
            expected, actual
        })) if expected == foreign_namespace.namespace && actual == source.namespace)
        );
    }
    let wrong_claim = ClaimId::from_digest([4; 32]);
    for key in [
        EditionIndexKey::owner(&owner, EditionSourceKey::Location(&source)).unwrap(),
        EditionIndexKey::element(&index, EditionSourceKey::Location(&source), &element).unwrap(),
    ] {
        assert!(
            matches!(key.require_claim(wrong_claim), Err(EditionIndexKeyError::Claim {
            expected, actual
        }) if expected == wrong_claim && actual == claim)
        );
    }
    assert!(matches!(
        EditionIndexKey::element(&index, EditionSourceKey::Location(&source), b"different"),
        Err(EditionIndexKeyError::Element)
    ));
    for length in [0, 32, 64, owner.len() - 1] {
        assert!(
            matches!(EditionIndexKey::owner(&owner[..length], EditionSourceKey::Location(&source)),
            Err(EditionIndexKeyError::Length { actual, expected })
                if actual == length && expected == owner.len())
        );
        assert!(matches!(EditionIndexKey::read_owner(&owner[..length]),
            Err(EditionIndexKeyError::Length { actual, expected })
                if actual == length && expected == owner.len()));
    }
    for length in [0, 3, 4, index.len() - 1] {
        assert!(EditionIndexKey::element_namespace_key(&index[..length]).is_err());
        assert!(
            matches!(EditionIndexKey::element(&index[..length], EditionSourceKey::Location(&source), &element),
            Err(EditionIndexKeyError::Length { actual, .. }) if actual == length)
        );
        assert!(matches!(EditionIndexKey::read_element(&index[..length]),
            Err(EditionIndexKeyError::Length { actual, .. }) if actual == length));
    }
    let mut wrong_length = index.clone();
    wrong_length[..4].copy_from_slice(&u32::MAX.to_be_bytes());
    match usize::try_from(4_u64 + u64::from(u32::MAX) + 96) {
        Ok(expected_length) => assert!(
            matches!(EditionIndexKey::element(&wrong_length, EditionSourceKey::Location(&source), &element),
            Err(EditionIndexKeyError::Length { actual, expected })
                if actual == index.len() && expected == expected_length)
        ),
        Err(_) => assert!(matches!(
            EditionIndexKey::element(&wrong_length, EditionSourceKey::Location(&source), &element),
            Err(EditionIndexKeyError::LengthOverflow { declared: u32::MAX })
        )),
    }
    let mut trailing_owner = owner.clone();
    trailing_owner.push(0);
    assert!(
        matches!(EditionIndexKey::owner(&trailing_owner, EditionSourceKey::Location(&source)),
        Err(EditionIndexKeyError::Length { actual, expected })
            if actual == owner.len() + 1 && expected == owner.len())
    );
    let mut trailing_element = index.clone();
    trailing_element.push(0);
    assert!(
        matches!(EditionIndexKey::element(&trailing_element, EditionSourceKey::Location(&source), &element),
        Err(EditionIndexKeyError::Length { actual, expected })
            if actual == index.len() + 1 && expected == index.len())
    );
}
