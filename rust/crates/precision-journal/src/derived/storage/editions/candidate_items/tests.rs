use std::cell::Cell;

use precision_claims::ReadCertificate;
use precision_project_format::encode_record;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::*;
use crate::derived::storage::Row;
use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;
use crate::derived::storage::namespace_measures::ReservedNamespaceMeasures;
use crate::derived::storage::namespace_rows::{RowsDigest, namespace_parts};
use crate::derived::tests::support::{RecordingAdmission, RecordingBounds};
use crate::derived::{NamespaceState, PendingCause};
use crate::schema::FamilyRole;
use crate::{DerivedError, JournalError};

fn physical_item_bytes(rows: &[Row]) -> u64 {
    rows.iter()
        .filter(|row| row.role() != FamilyRole::Namespaces)
        .map(|row| (row.key().len() + row.value().len() + 32) as u64)
        .sum()
}

#[test]
fn all_six_candidate_kinds_match_owned_record_oracles_with_actual_edition_and_index_key_bytes() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let (legacy, rows) = namespace_parts(namespace, &candidate).unwrap();
    let expected_physical = physical_item_bytes(&rows);
    let expected_values = rows
        .iter()
        .filter(|row| row.role() == FamilyRole::Items)
        .map(|row| row.value().len() as u64)
        .sum::<u64>();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let measured = measure_candidate(namespace, &candidate, &memory, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .expect("candidate measurement completed");
    let facts = measured.measures();
    assert_eq!(facts.counts, legacy.counts);
    assert_eq!(facts.counts.claims, candidate.claims.len() as u64);
    assert_eq!(facts.counts.reads, 1);
    assert_eq!(facts.counts.references, 1);
    assert_eq!(facts.counts.return_reads, 1);
    assert_eq!(facts.counts.return_queries, 1);
    assert_eq!(facts.counts.refusals, 1);
    assert_eq!(facts.content_digest, legacy.content_digest);
    assert_eq!(facts.bytes, expected_physical);
    assert_eq!(facts.bytes, legacy.bytes);
    assert_eq!(facts.memory, expected_values);
    assert!(facts.mapping_present && facts.evidence_present && facts.read_revision_present);
    assert_eq!(
        memory.retained_bytes(),
        32 + size_of::<ReservedNamespaceMeasures<'_, '_, RecordingAdmission>>() as u64
    );
    eprintln!(
        "candidate_item_measure_workspace={} physical_bytes={} stored_value_bytes={}",
        admission.peak.get(),
        facts.bytes,
        facts.memory
    );
    drop(measured);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn catalogue_candidate_retains_admitted_measures_and_matches_the_owned_header() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let (expected, _) = namespace_parts(namespace, &candidate).unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let (catalogue, measures, header) =
        super::super::candidate_catalogue::prepare_candidate_catalogue(
            namespace,
            candidate,
            &memory,
            &mut || Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("candidate preparation completed");
    assert_eq!(catalogue.header(), &expected);
    assert!(memory.retained_bytes() > 32);
    drop((catalogue, measures, header));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn catalogue_candidate_preserves_the_original_stop_and_live_sibling() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut calls = 0;
    let failure = super::super::candidate_catalogue::prepare_candidate_catalogue(
        namespace,
        candidate,
        &memory,
        &mut || {
            calls += 1;
            if calls == 64 {
                Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 63,
                        attempted: 64,
                    },
                ))
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert!(matches!(
        failure,
        JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 63,
            attempted: 64,
        })
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn catalogue_candidate_order_failure_is_not_stored_row_damage() {
    let mut candidate = all_kinds_candidate();
    candidate.claims.push(candidate.claims[0].clone());
    let namespace = candidate.recipe.namespace().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let failure = super::super::candidate_catalogue::prepare_candidate_catalogue(
        namespace,
        candidate,
        &memory,
        &mut || Ok(()),
    )
    .unwrap_err();
    assert!(matches!(
        failure,
        JournalError::Derived(DerivedError::CandidatePreparation(_))
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_empty_unaccepted_candidate_has_the_actual_empty_digest_and_no_physical_item_bytes() {
    let mut candidate = all_kinds_candidate();
    candidate.claims.clear();
    candidate.reads = ReadCertificate::new(Vec::new());
    candidate.qualification = None;
    candidate.evidence = None;
    candidate.read_revision = None;
    candidate.state = NamespaceState::Pending {
        cause: PendingCause::MissingOutput,
    };
    let namespace = candidate.recipe.namespace().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let measured = measure_candidate(namespace, &candidate, &memory, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .expect("candidate measurement completed");
    let facts = measured.measures();
    assert_eq!(facts.counts.total(), 0);
    assert_eq!(facts.bytes, 0);
    assert_eq!(facts.memory, 0);
    assert_eq!(facts.content_digest, RowsDigest::new().finish());
    assert!(!facts.mapping_present && !facts.evidence_present && !facts.read_revision_present);
}

#[test]
fn an_item_larger_than_scratch_is_counted_and_hashed_without_a_serialized_record_allocation() {
    let mut candidate = all_kinds_candidate();
    candidate.claims =
        vec![crate::derived::storage::editions::tests::item_fixture::large_comment_claim()];
    let namespace = candidate.recipe.namespace().unwrap();
    let claim_bytes = encode_record(&candidate.claims[0]).unwrap();
    assert!(claim_bytes.len() > 4096);
    let (legacy, rows) = namespace_parts(namespace, &candidate).unwrap();
    let expected_physical = physical_item_bytes(&rows);
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let mut measured = None;
    let allocations = allocation_counter::measure(|| {
        measured = Some(
            measure_candidate(namespace, &candidate, &memory, &mut || Ok(()))
                .unwrap()
                .continue_value()
                .expect("candidate measurement completed"),
        );
    });
    let measured = measured.unwrap();
    assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
    assert_eq!(measured.measures().content_digest, legacy.content_digest);
    assert_eq!(measured.measures().bytes, expected_physical);
    assert_eq!(measured.measures().counts.claims, 1);
    assert!(measured.measures().memory >= claim_bytes.len() as u64);
    eprintln!(
        "candidate_large_claim_bytes={} heap_peak={} original_workspace_peak={}",
        claim_bytes.len(),
        allocations.bytes_max,
        admission.peak.get()
    );
    drop(measured);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn zero_workspace_refuses_before_candidate_emission_or_heap_allocation() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let mut outcome = None;
    let mut checkpoint_called = false;
    let allocations = allocation_counter::measure(|| {
        outcome = Some(measure_candidate(
            namespace,
            &candidate,
            &memory,
            &mut || {
                checkpoint_called = true;
                Ok(())
            },
        ));
    });
    assert!(
        matches!(outcome.unwrap().unwrap_err(), CandidateItemsError::Source(JournalError::Derived(
        DerivedError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 0, attempted })
    )) if attempted == size_of::<ReservedNamespaceMeasures<'_, '_, ResourceBounds>>() as u64)
    );
    assert!(!checkpoint_called);
    assert_eq!(allocations.bytes_max, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn exact_workspace_boundary_preserves_the_original_account_and_live_sibling() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let admission = RecordingBounds::default();
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    drop(
        measure_candidate(namespace, &candidate, &memory, &mut || Ok(()))
            .unwrap()
            .continue_value()
            .expect("candidate measurement completed"),
    );
    let peak = admission.peak.get();
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    for limit in [peak - 1, peak] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let measured = measure_candidate(namespace, &candidate, &memory, &mut || Ok(()));
        if limit == peak {
            drop(
                measured
                    .unwrap()
                    .continue_value()
                    .expect("candidate measurement completed"),
            );
        } else {
            assert!(
                matches!(measured.unwrap_err(), CandidateItemsError::Source(JournalError::Derived(
                DerivedError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })
            )) if actual == limit && attempted == peak)
            );
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
    eprintln!("candidate_exact_item_measure_workspace={peak}");
}

#[test]
fn duplicate_or_unsorted_claims_cannot_silently_change_the_physical_order_digest() {
    for duplicate in [false, true] {
        let mut candidate = all_kinds_candidate();
        if duplicate {
            candidate.claims[1] = candidate.claims[0].clone();
        } else {
            candidate.claims.swap(0, 1);
        }
        let previous = candidate.claims[0].id();
        let current = candidate.claims[1].id();
        let namespace = candidate.recipe.namespace().unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
        let memory = ScopedMemory::new(&bounds);
        let refused =
            measure_candidate(namespace, &candidate, &memory, &mut || Ok(())).unwrap_err();
        assert!(
            matches!(refused, CandidateItemsError::ClaimOrder { previous: actual_previous, current: actual_current }
            if actual_previous == previous && actual_current == current)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn the_original_checkpoint_refusal_survives_canonical_counting_and_releases_only_its_own_frames() {
    let candidate = all_kinds_candidate();
    let namespace = candidate.recipe.namespace().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut calls = 0;
    let refused = measure_candidate(namespace, &candidate, &memory, &mut || {
        calls += 1;
        if calls == 64 {
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 63,
                    attempted: 64,
                },
            ))
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert_eq!(calls, 64);
    assert!(matches!(
        refused,
        CandidateItemsError::Source(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 63,
                attempted: 64
            }
        ))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn actual_candidate_measures_feed_complete_production_without_a_header_or_recipe_clone() {
    use super::super::prepared_production::PreparedProduction;
    use super::super::production::NamespaceProduction;
    use precision_binary_model::InputIdentity;

    let mut candidate = all_kinds_candidate();
    candidate.recipe.decoder.frozen_inputs =
        vec![precision_reproducibility::FrozenInputIdentity::of_content(b"captured"); 10_000];
    let namespace = candidate.recipe.namespace().unwrap();
    let (legacy, rows) = namespace_parts(namespace, &candidate).unwrap();
    let attestation = Some(InputIdentity::of_content(
        b"actual complete producing attestation",
    ));
    let expected = NamespaceProduction {
        namespace,
        recipe: candidate.recipe.clone(),
        read_revision: candidate.read_revision,
        mapping: candidate
            .qualification
            .as_ref()
            .map(|qualification| qualification.mapping),
        evidence: candidate.evidence,
        bytes: physical_item_bytes(&rows),
        memory: rows
            .iter()
            .filter(|row| row.role() == FamilyRole::Items)
            .map(|row| row.value().len() as u64)
            .sum(),
        counts: legacy.counts,
        content_digest: legacy.content_digest,
        producing_attestation: attestation,
    };
    let expected_bytes = encode_record(&expected).unwrap();
    assert!(expected_bytes.len() > 4096);
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let measured = measure_candidate(namespace, &candidate, &memory, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .expect("candidate measurement completed");
    let mut prepared = None;
    let allocations = allocation_counter::measure(|| {
        prepared = Some(
            PreparedProduction::from_candidate(
                &candidate,
                measured.measures(),
                attestation,
                &memory,
            )
            .unwrap()
            .continue_value()
            .expect("preparation completed"),
        );
    });
    let prepared = prepared.unwrap();
    assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
    assert!(std::ptr::eq(
        prepared.value().recipe,
        &raw const candidate.recipe
    ));
    assert_eq!(encode_record(prepared.value()).unwrap(), expected_bytes);
    assert_eq!(
        prepared.location().edition,
        expected.identity_in(&memory).unwrap()
    );
    assert_eq!(prepared.value().bytes, legacy.bytes);
    drop(measured);
    assert_eq!(
        memory.retained_bytes(),
        32 + size_of::<PreparedProduction<'_, '_, '_, RecordingAdmission>>() as u64
    );
    eprintln!(
        "actual_candidate_production_bytes={} constructor_heap_peak={} original_workspace_peak={}",
        expected_bytes.len(),
        allocations.bytes_max,
        admission.peak.get()
    );
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
