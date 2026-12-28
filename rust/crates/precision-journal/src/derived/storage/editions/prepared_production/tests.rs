use std::cell::Cell;

use precision_project_format::{CompareSink, EmissionMode, emit_scoped, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::super::production::ProductionBindingError;
use super::*;
use crate::derived::storage::editions::tests::item_fixture::item_fixture_with_header;
use crate::derived::tests::support::{
    RecordingAdmission, RecordingBounds, stored_header_with_frozen_inputs,
};

fn physical_items(header: &NamespaceHeader) -> NamespaceMeasures {
    item_fixture_with_header(header).recorded_measures()
}

#[test]
fn preparation_preserves_a_prior_typed_stop_and_live_sibling() {
    let header = stored_header_with_frozen_inputs(16);
    let items = physical_items(&header);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(
            PreparedProduction::from_header(&header, &items, None, &memory)
                .unwrap()
                .is_break()
        );
        assert_eq!(memory.retained_bytes(), 32);
        Err::<(), _>(std::io::Error::other("original preparation stop"))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original preparation stop")
    );
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn preparation_keeps_logical_lifecycle_outside_an_unaccepted_producing_identity() {
    let mut header = stored_header_with_frozen_inputs(16);
    header.read_revision = None;
    header.mapping = None;
    header.evidence = None;
    header.state = crate::NamespaceState::Pending {
        cause: crate::PendingCause::MissingOutput,
    };
    let items = NamespaceMeasures {
        counts: crate::derived::storage::kind_counts::KindCounts::default(),
        bytes: 0,
        memory: 0,
        content_digest: crate::derived::storage::namespace_rows::RowsDigest::new().finish(),
        mapping_present: false,
        evidence_present: false,
        read_revision_present: false,
    };
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let before = PreparedProduction::from_header(&header, &items, None, &memory)
        .unwrap()
        .continue_value()
        .expect("preparation completed");
    let identity = *before.location();
    let bytes = encode_record(before.value()).unwrap();
    assert_eq!(before.value().read_revision, None);
    assert_eq!(before.value().producing_attestation, None);
    drop(before);
    header.state = crate::NamespaceState::Pending {
        cause: crate::PendingCause::ChangedReads,
    };
    header.confirmed_content_digest =
        Some(InputIdentity::of_content(b"separate confirmed control"));
    let after = PreparedProduction::from_header(&header, &items, None, &memory)
        .unwrap()
        .continue_value()
        .expect("preparation completed");
    assert_eq!(*after.location(), identity);
    assert_eq!(encode_record(after.value()).unwrap(), bytes);
    drop(after);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn borrowed_preparation_keeps_complete_owned_bytes_without_cloning_large_recipe_metadata() {
    let header = stored_header_with_frozen_inputs(10_000);
    let items = physical_items(&header);
    assert_ne!(items.bytes, header.bytes);
    assert_ne!(items.counts, header.counts);
    let attestation = Some(InputIdentity::of_content(b"complete producing attestation"));
    let expected = NamespaceProduction {
        namespace: header.recipe.namespace().unwrap(),
        recipe: header.recipe.clone(),
        read_revision: header.read_revision,
        mapping: header.mapping,
        evidence: header.evidence,
        bytes: items.bytes,
        memory: items.memory,
        counts: items.counts,
        content_digest: items.content_digest,
        producing_attestation: attestation,
    };
    let bytes = encode_record(&expected).unwrap();
    assert!(bytes.len() > 4096);
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let expected_identity = expected.identity_in(&memory).unwrap();
    admission.peak.set(0);
    let mut prepared = None;
    let allocations = allocation_counter::measure(|| {
        prepared = Some(
            PreparedProduction::from_header(&header, &items, attestation, &memory)
                .unwrap()
                .continue_value()
                .expect("preparation completed"),
        );
    });
    let prepared = prepared.unwrap();
    assert!(allocations.bytes_max <= 4096, "{allocations:?}");
    assert!(std::ptr::eq(
        prepared.value().recipe,
        &raw const header.recipe
    ));
    assert_eq!(encode_record(prepared.value()).unwrap(), bytes);
    assert_eq!(
        crate::derived::storage::record_length(prepared.value()).unwrap(),
        bytes.len() as u64
    );
    let mut sink = CompareSink::new(&bytes);
    emit_scoped(prepared.value(), EmissionMode::Record, &mut sink).unwrap();
    sink.finish().unwrap();
    assert_eq!(prepared.location().namespace, expected.namespace);
    assert_eq!(prepared.location().edition, expected_identity);
    assert_eq!(
        memory.retained_bytes(),
        32 + size_of::<PreparedProduction<'_, '_, '_, RecordingAdmission>>() as u64
    );
    eprintln!(
        "prepared_production_source_bytes={} heap_peak_bytes={} workspace_peak_bytes={}",
        bytes.len(),
        allocations.bytes_max,
        admission.peak.get()
    );
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn preparation_preserves_the_original_exact_workspace_refusal_and_live_sibling() {
    let header = stored_header_with_frozen_inputs(16);
    let items = physical_items(&header);
    let attestation = Some(InputIdentity::of_content(b"producing attestation"));
    let admission = RecordingBounds::default();
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let prepared = PreparedProduction::from_header(&header, &items, attestation, &memory)
        .unwrap()
        .continue_value()
        .expect("preparation completed");
    let peak = admission.peak.get();
    drop(prepared);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    for limit in [peak - 1, peak] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let outcome = PreparedProduction::from_header(&header, &items, attestation, &memory);
        if limit == peak {
            drop(
                outcome
                    .unwrap()
                    .continue_value()
                    .expect("preparation completed"),
            );
        } else {
            assert!(
                matches!(outcome.unwrap_err(), PreparedProductionError::Source(DerivedError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })) if actual == limit && attempted == peak)
            );
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
    eprintln!("prepared_production_exact_workspace_bytes={peak}");
}

#[test]
fn zero_workspace_refuses_preparation_before_any_recipe_or_diagnostic_allocation() {
    let header = stored_header_with_frozen_inputs(16);
    let items = physical_items(&header);
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let mut outcome = None;
    let allocations = allocation_counter::measure(|| {
        outcome = Some(PreparedProduction::from_header(
            &header, &items, None, &memory,
        ));
    });
    assert!(
        matches!(outcome.unwrap().unwrap_err(), PreparedProductionError::Source(DerivedError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 0, attempted })) if attempted == size_of::<PreparedProduction<'_, '_, '_, ResourceBounds>>() as u64)
    );
    assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn inconsistent_execution_bindings_keep_their_exact_namespace_without_diagnostic_allocation() {
    for accepted in [false, true] {
        let mut header = stored_header_with_frozen_inputs(16);
        let items = physical_items(&header);
        let expected = header.recipe.namespace().unwrap();
        let attestation = if accepted {
            assert!(header.read_revision.is_some());
            None
        } else {
            header.read_revision = None;
            Some(InputIdentity::of_content(
                b"unaccepted producing attestation",
            ))
        };
        let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut outcome = None;
        let allocations = allocation_counter::measure(|| {
            outcome = Some(PreparedProduction::from_header(
                &header,
                &items,
                attestation,
                &memory,
            ));
        });
        match (accepted, outcome.unwrap().unwrap_err()) {
            (
                true,
                PreparedProductionError::Binding(ProductionBindingError::MissingAttestation {
                    namespace,
                }),
            )
            | (
                false,
                PreparedProductionError::Binding(
                    ProductionBindingError::AttestationWithoutReadRevision { namespace },
                ),
            ) => assert_eq!(namespace, expected),
            other => {
                panic!("the original producing-binding direction must remain typed: {other:?}")
            }
        }
        assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
