use precision_claims::NamespaceId;
use precision_project_format::encode_identity;
use precision_resource_bounds::{ResourceBoundError, ResourceBounds};

use super::*;
use crate::NamespaceUnverified;
use crate::derived::tests::support::RecordingAdmission;

fn capacities() -> (Vec<u8>, InputIdentity) {
    let members = ResourceBound::iter()
        .map(|bound| {
            (
                bound.name().to_owned(),
                serde_json::Value::String(u64::MAX.to_string()),
            )
        })
        .collect();
    let owned: RunAttestation = serde_json::from_value(serde_json::Value::Object(members)).unwrap();
    assert_eq!(owned.iter().count(), ResourceBound::COUNT);
    let bytes = encode_identity(&owned).unwrap();
    let identity = InputIdentity::of_content(&bytes);
    (bytes, identity)
}

#[test]
fn owned_attestation_extent_uses_the_physical_row_without_charging_a_copy() {
    let (bytes, identity) = capacities();
    let namespace = NamespaceId::new(InputIdentity::of_content(b"attestation extent owner"));
    let key = super::super::location::EditionLocation {
        namespace,
        edition: super::super::identity::EditionIdentity::new(identity),
    }
    .key();
    let extent = (key.len() + bytes.len()) as u64;
    for limit in [extent - 1, extent] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let result = check_extent((&key, &bytes), &memory);
        if limit == extent {
            assert!(matches!(result, Ok(ControlFlow::Continue(None))));
        } else {
            let ControlFlow::Continue(Some(scope)) = result.unwrap() else {
                panic!("verified physical extent was not reported");
            };
            let expected = NamespaceUnverified {
                namespace,
                operation: UnverifiedOperation::AttestationRow,
                limit,
                figure: UnverifiedFigure::Exact(extent),
            };
            assert_eq!(scope.with_namespace(namespace), expected);
            let refusal = DerivedError::NamespaceUnverified {
                outcome: scope.with_namespace(namespace),
            };
            assert_eq!(
                NamespaceUnverified::of_refusal(namespace, expected.operation, &refusal),
                Some(expected)
            );
            assert_eq!(
                NamespaceUnverified::of_refusal(
                    namespace,
                    UnverifiedOperation::HeaderValidation,
                    &refusal
                ),
                None
            );
            let nested = super::super::namespace_read::request::scoped(
                namespace,
                UnverifiedOperation::HeaderValidation,
                refusal.into(),
            )
            .unwrap();
            assert_eq!(nested, expected);
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn every_original_capacity_is_checked_without_an_owned_map_and_siblings_remain_charged() {
    let (bytes, identity) = capacities();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: std::cell::Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let allocations = allocation_counter::measure(|| {
        let ControlFlow::Continue(first) =
            read_source(&bytes, &identity, &memory, None, None).unwrap()
        else {
            panic!("unexpected stop")
        };
        let retained = memory.retained_bytes();
        assert_eq!(retained, size_of_val(&first) as u64);
        let ControlFlow::Continue(second) =
            read_source(&bytes, &identity, &memory, None, None).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(memory.retained_bytes(), retained * 2);
        for facts in [&first, &second] {
            for bound in ResourceBound::iter() {
                assert!(facts.contains(bound), "{bound:?}");
            }
        }
        drop(first);
        assert_eq!(memory.retained_bytes(), retained);
        drop(second);
        assert_eq!(memory.retained_bytes(), 0);
    });
    eprintln!(
        "attestation source bytes={}, workspace={}, allocation={allocations:?}",
        bytes.len(),
        admission.peak.get()
    );
    let scalar_scratch = u64::try_from(u64::MAX.to_string().len()).unwrap();
    assert!(
        allocations.bytes_max <= scalar_scratch * 2,
        "{allocations:?}"
    );
    let empty = b"{}";
    let ControlFlow::Continue(facts) = read_source(
        empty,
        &InputIdentity::of_content(empty),
        &memory,
        None,
        None,
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    for bound in ResourceBound::iter() {
        assert!(!facts.contains(bound), "{bound:?}");
    }
    drop(facts);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn complete_original_capacity_identity_rejects_substitution() {
    let (bytes, actual) = capacities();
    let expected = InputIdentity::of_content(b"different complete capacity row");
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let failure = read_source(&bytes, &expected, &memory, None, None).unwrap_err();
    let DerivedError::StoredRow(source) = failure else {
        panic!("{failure:?}")
    };
    assert!(matches!(source.downcast_ref::<AttestationSourceError>(),
        Some(AttestationSourceError::Identity { expected: found_expected, actual: found_actual })
            if *found_expected == expected && *found_actual == actual));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn fixed_membership_admission_and_source_scratch_share_the_original_account() {
    let (bytes, identity) = capacities();
    let measured = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: std::cell::Cell::new(0),
    };
    let memory = ScopedMemory::new(&measured);
    let ControlFlow::Continue(facts) = read_source(&bytes, &identity, &memory, None, None).unwrap()
    else {
        panic!("unexpected stop")
    };
    let peak = measured.peak.get();
    drop(facts);
    assert_eq!(memory.retained_bytes(), 0);
    for limit in [peak - 1, peak] {
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
            peak: std::cell::Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let outcome = read_source(&bytes, &identity, &memory, None, None);
        if limit == peak {
            let ControlFlow::Continue(facts) = outcome.unwrap() else {
                panic!("unexpected stop")
            };
            assert!(facts.contains(ResourceBound::PassMemory));
            drop(facts);
        } else {
            assert!(
                matches!(&outcome, Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: actual_limit, attempted,
                })) if *actual_limit == limit && *attempted == peak),
                "{outcome:?}"
            );
        }
        assert_eq!(memory.retained_bytes(), 0);
    }
}
