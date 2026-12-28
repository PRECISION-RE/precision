use super::*;
use crate::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBoundError, ResourceBounds,
    ResourceRunOwner, ResourceUsage,
};
use std::error::Error;

fn owner(capacity: u64) -> ResourceRunOwner {
    ResourceRunOwner::builder()
        .bounds(
            &ResourceBounds::builder()
                .pass_memory_bytes(capacity)
                .project_record_size_bytes(capacity)
                .build(),
        )
        .declarations(
            &[
                (ResourceBound::PassMemory, BoundRole::Attestation),
                (ResourceBound::ProjectRecordSize, BoundRole::Attestation),
            ]
            .into_iter()
            .collect::<BoundDeclarations>(),
        )
        .build()
}

#[test]
fn content_visits_preserve_text_and_original_capacity_ownership() {
    for capacity in [32, 33] {
        let original = owner(capacity);
        let wrong = owner(capacity);
        let mut text = original
            .resources()
            .reserve_payload_bound(ResourceBound::ProjectRecordSize, &ResourceUsage::default())
            .unwrap()
            .into_text()
            .unwrap();
        text.append("accepted\"\\\né").unwrap();
        assert_eq!(text.with_content(str::len), "accepted\"\\\né".len());
        text.with_content(|content| assert_eq!(content, "accepted\"\\\né"));
        assert!(matches!(
            wrong.complete_text(text),
            Err(ResourceTextError::OwnerMismatch)
        ));
    }
    let original = owner(3);
    let mut text = original
        .resources()
        .reserve_payload_bound(ResourceBound::ProjectRecordSize, &ResourceUsage::default())
        .unwrap()
        .into_text()
        .unwrap();
    text.append("abc").unwrap();
    let expected = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::ProjectRecordSize,
        limit: 3,
        attempted: 4,
    });
    assert_eq!(text.append("d"), Err(expected));
    text.with_content(|content| assert_eq!(content, "abc"));
    assert_eq!(
        text.with_content(|_| Result::<(), _>::Err(expected)),
        Err(expected)
    );
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        text.with_content(|_| panic!("scoped content visitor unwind"));
    }));
    assert!(unwind.is_err());
    text.with_content(|content| assert_eq!(content, "abc"));
    let completed = original.complete_text(text).unwrap();
    assert_eq!(completed, "abc");
    assert_eq!(completed.capacity(), 3);
}

#[test]
fn exact_original_owner_completes_after_exhaustion_without_refund_or_growth() {
    let owner = owner(32);
    let resources = owner.resources();
    let usage = ResourceUsage::default();
    resources
        .charge_usage(ResourceBound::PassMemory, &usage, 7)
        .unwrap();
    let mut text = resources
        .reserve_payload_bound_up_to(ResourceBound::ProjectRecordSize, &usage, 25)
        .unwrap()
        .into_text()
        .unwrap();
    let expected = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 32,
        attempted: 33,
    });
    assert_eq!(
        resources.charge_usage(ResourceBound::PassMemory, &usage, 1),
        Err(expected)
    );
    text.append("first").unwrap();
    text.append(" and the remaining20").unwrap();
    let completed = owner.complete_text(text).unwrap();
    assert_eq!(completed, "first and the remaining20");
    assert_eq!(completed.capacity(), 25);
    assert_eq!(owner.validate_publication(), Err(expected));
    drop(completed);
    assert_eq!(
        resources.charge_usage(ResourceBound::PassMemory, &usage, 1),
        Err(expected)
    );
}

#[test]
fn a_lookalike_owner_cannot_extract_original_backing_and_debug_keeps_capacity_private() {
    let mut debug = Vec::new();
    for capacity in [32, 33] {
        let original = owner(capacity);
        let wrong = owner(capacity);
        let mut text = original
            .resources()
            .reserve_payload_bound(ResourceBound::ProjectRecordSize, &ResourceUsage::default())
            .unwrap()
            .into_text()
            .unwrap();
        text.append("private backing").unwrap();
        debug.push(format!("{text:?}"));
        assert!(matches!(
            wrong.complete_text(text),
            Err(ResourceTextError::OwnerMismatch)
        ));
    }
    assert_eq!(debug.first(), debug.last());
    assert!(!debug[0].contains("private backing"));
}

#[test]
fn text_overflow_preserves_original_typed_bound_and_accepted_prefix() {
    let owner = owner(3);
    let mut text = owner
        .resources()
        .reserve_payload_bound(ResourceBound::ProjectRecordSize, &ResourceUsage::default())
        .unwrap()
        .into_text()
        .unwrap();
    text.append("abc").unwrap();
    let expected = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::ProjectRecordSize,
        limit: 3,
        attempted: 4,
    });
    assert_eq!(text.append("d"), Err(expected));
    assert_eq!(owner.validate_publication(), Err(expected));
    assert_eq!(owner.complete_text(text).unwrap(), "abc");
}

#[cfg(target_pointer_width = "64")]
#[test]
fn unallocatable_admitted_capacity_retains_the_actual_allocation_cause() {
    let owner = owner(u64::MAX);
    let failure = owner
        .resources()
        .reserve_payload_bound(ResourceBound::ProjectRecordSize, &ResourceUsage::default())
        .unwrap()
        .into_text()
        .unwrap_err();
    assert!(matches!(failure, ResourceTextError::Allocation(_)));
    assert!(
        failure
            .source()
            .unwrap()
            .downcast_ref::<std::collections::TryReserveError>()
            .is_some()
    );
}
