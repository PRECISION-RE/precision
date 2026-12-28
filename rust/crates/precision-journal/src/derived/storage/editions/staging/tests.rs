use std::cell::Cell;
use std::ops::{Bound, ControlFlow};

use precision_binary_model::InputIdentity;
use precision_project_format::{encode_identity, encode_record};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    ResourceBound, ResourceBoundError, ResourceBounds, RunAttestation,
};
use precision_store::{CommitError, KeyValue, Store, StoreRead, StoreWriter};

use super::super::prepared_production::PreparedProduction;
use super::super::tests::item_fixture::{ItemFixture, item_fixture_with_header};
use super::*;
use crate::derived::NamespaceHeader;
use crate::derived::tests::support::{RecordingAdmission, stored_header_with_frozen_inputs};
use crate::schema::FamilyRole;
use crate::{DerivedError, JournalError};

fn header(inputs: usize) -> NamespaceHeader {
    let mut header = stored_header_with_frozen_inputs(inputs);
    header.mapping = None;
    header.evidence = None;
    header
}

fn attestation_identity() -> InputIdentity {
    let attestation: RunAttestation = serde_json::from_slice(b"{}").unwrap();
    InputIdentity::of_content(&encode_identity(&attestation).unwrap())
}

fn family_rows(fixture: &ItemFixture) -> Vec<Vec<KeyValue>> {
    let reader = fixture.store.read().unwrap();
    [
        FamilyRole::Catalog,
        FamilyRole::Namespaces,
        FamilyRole::Items,
        FamilyRole::Owners,
        FamilyRole::Elements,
        FamilyRole::Attestations,
    ]
    .into_iter()
    .map(|role| {
        let mut rows = Vec::new();
        reader
            .visit_range(
                fixture.tables.table(role).unwrap(),
                Bound::Unbounded,
                Bound::Unbounded,
                &mut |key, value| {
                    rows.push(KeyValue::new(key.to_vec(), value.to_vec()));
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
        rows
    })
    .collect()
}

fn remove_envelope(fixture: &ItemFixture) {
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(fixture.tables.namespaces().unwrap(), &fixture.source.key())
        .unwrap();
    writer.commit().unwrap();
}

#[test]
fn an_absent_envelope_is_inserted_exactly_with_a_retained_original_account_receipt() {
    let header = header(16);
    let fixture = item_fixture_with_header(&header);
    let before = family_rows(&fixture);
    remove_envelope(&fixture);
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let prepared = PreparedProduction::from_header(
        &header,
        &fixture.recorded_measures(),
        Some(attestation_identity()),
        &memory,
    )
    .unwrap()
    .continue_value()
    .expect("preparation completed");
    assert_eq!(*prepared.location(), fixture.source);
    let bytes = encode_record(prepared.value()).unwrap();
    let retained = memory.retained_bytes();
    let mut calls = 0;
    let mut writer = fixture.store.write().unwrap();
    let receipt = prepared
        .stage(&mut writer, &fixture.tables, &mut || {
            calls += 1;
            Ok(())
        })
        .unwrap()
        .continue_value()
        .expect("production staging completed");
    assert!(calls > 1);
    assert_eq!(receipt.inserted_length, Some(bytes.len() as u64));
    assert_eq!(
        memory.retained_bytes(),
        retained + size_of::<ReservedEditionWrite<'_, '_, RecordingAdmission>>() as u64
    );
    writer.commit().unwrap();
    assert_eq!(family_rows(&fixture), before);
    drop(prepared);
    assert_eq!(
        memory.retained_bytes(),
        32 + size_of::<ReservedEditionWrite<'_, '_, RecordingAdmission>>() as u64
    );
    assert!(receipt.inserted_length.is_some());
    drop(receipt);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!(
        "production_stage_checkpoint_calls={calls} original_workspace_peak={}",
        admission.peak.get()
    );
}

#[test]
fn a_large_identical_envelope_is_compared_in_place_under_small_original_workspace() {
    let header = header(10_000);
    let fixture = item_fixture_with_header(&header);
    let before = family_rows(&fixture);
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let prepared = PreparedProduction::from_header(
        &header,
        &fixture.recorded_measures(),
        Some(attestation_identity()),
        &memory,
    )
    .unwrap()
    .continue_value()
    .expect("preparation completed");
    assert_eq!(*prepared.location(), fixture.source);
    let encoded_length = encode_record(prepared.value()).unwrap().len();
    assert!(encoded_length > 4096);
    let mut writer = fixture.store.write().unwrap();
    let receipt = prepared
        .stage(&mut writer, &fixture.tables, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .expect("production staging completed");
    assert_eq!(receipt.inserted_length, None);
    writer.commit().unwrap();
    assert_eq!(family_rows(&fixture), before);
    assert!(admission.peak.get() <= 4096);
    eprintln!(
        "unchanged_production_bytes={encoded_length} original_workspace_peak={}",
        admission.peak.get()
    );
    drop(receipt);
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn different_bytes_at_the_same_immutable_key_refuse_with_exact_source_and_preserve_all_family_rows()
{
    let header = header(16);
    let fixture = item_fixture_with_header(&header);
    let mut corrupt = fixture.store.write().unwrap();
    corrupt
        .put(
            fixture.tables.namespaces().unwrap(),
            &fixture.source.key(),
            b"different immutable bytes",
        )
        .unwrap();
    corrupt.commit().unwrap();
    let before = family_rows(&fixture);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let prepared = PreparedProduction::from_header(
        &header,
        &fixture.recorded_measures(),
        Some(attestation_identity()),
        &memory,
    )
    .unwrap()
    .continue_value()
    .expect("preparation completed");
    let mut writer = fixture.store.write().unwrap();
    let refused = prepared
        .stage(&mut writer, &fixture.tables, &mut || Ok(()))
        .unwrap_err();
    assert!(
        matches!(refused, ImmutableStageError::Conflict { location, generation, record: super::record_id::ImmutableRecordId::Production }
        if *location == fixture.source && generation == fixture.tables.generation())
    );
    writer.commit().unwrap();
    assert_eq!(family_rows(&fixture), before);
}

#[test]
fn a_large_new_envelope_refuses_its_staging_buffer_before_reserving_any_store_bytes() {
    let header = header(10_000);
    let fixture = item_fixture_with_header(&header);
    remove_envelope(&fixture);
    let before = family_rows(&fixture);
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let prepared = PreparedProduction::from_header(
        &header,
        &fixture.recorded_measures(),
        Some(attestation_identity()),
        &memory,
    )
    .unwrap()
    .continue_value()
    .expect("preparation completed");
    let length = encode_record(prepared.value()).unwrap().len() as u64;
    let mut writer = fixture.store.write().unwrap();
    let refused = prepared
        .stage(&mut writer, &fixture.tables, &mut || Ok(()))
        .unwrap_err();
    assert!(
        matches!(refused, ImmutableStageError::Source(JournalError::Derived(
        DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: 4096, attempted,
        })
    )) if attempted > length)
    );
    writer.commit().unwrap();
    assert_eq!(family_rows(&fixture), before);
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_mid_fill_original_stop_poisons_the_writer_and_leaves_all_durable_family_bytes_unchanged() {
    let header = header(16);
    let fixture = item_fixture_with_header(&header);
    remove_envelope(&fixture);
    let before = family_rows(&fixture);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let prepared = PreparedProduction::from_header(
        &header,
        &fixture.recorded_measures(),
        Some(attestation_identity()),
        &memory,
    )
    .unwrap()
    .continue_value()
    .expect("preparation completed");
    let retained = memory.retained_bytes();
    let mut total_calls = 0;
    let mut calibration = fixture.store.write().unwrap();
    let receipt = prepared
        .stage(&mut calibration, &fixture.tables, &mut || {
            total_calls += 1;
            Ok(())
        })
        .unwrap()
        .continue_value()
        .expect("production staging completed");
    drop(receipt);
    drop(calibration);
    assert_eq!(family_rows(&fixture), before);
    assert!(total_calls > 2);
    for fail_at in [total_calls - 1, total_calls] {
        let mut calls = 0;
        let mut writer = fixture.store.write().unwrap();
        let refused = prepared
            .stage(&mut writer, &fixture.tables, &mut || {
                calls += 1;
                if calls == fail_at {
                    Err(JournalError::ResourceAdmission(
                        ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassTimeBudget,
                            limit: fail_at - 1,
                            attempted: fail_at,
                        },
                    ))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert_eq!(calls, fail_at);
        assert!(
            matches!(refused, ImmutableStageError::Source(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget, limit, attempted,
            }
        )) if limit == fail_at - 1 && attempted == fail_at)
        );
        assert!(matches!(
            writer.commit(),
            Err(CommitError::IncompleteReservation)
        ));
        assert_eq!(family_rows(&fixture), before);
        assert_eq!(memory.retained_bytes(), retained);
    }
    drop(prepared);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!("reached_production_fill_stop_last_calls={total_calls}");
}

#[test]
fn an_original_checkpoint_mismatch_is_not_reclassified_as_an_immutable_source_conflict() {
    let header = header(16);
    let fixture = item_fixture_with_header(&header);
    let before = family_rows(&fixture);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let prepared = PreparedProduction::from_header(
        &header,
        &fixture.recorded_measures(),
        Some(attestation_identity()),
        &memory,
    )
    .unwrap()
    .continue_value()
    .expect("preparation completed");
    let mut calls = 0;
    let mut writer = fixture.store.write().unwrap();
    let refused = prepared
        .stage(&mut writer, &fixture.tables, &mut || {
            calls += 1;
            if calls == 2 {
                Err(JournalError::Emission(
                    precision_project_format::EmissionError::Mismatch,
                ))
            } else {
                Ok(())
            }
        })
        .unwrap_err();
    assert_eq!(calls, 2);
    assert!(matches!(
        refused,
        ImmutableStageError::Source(JournalError::Emission(
            precision_project_format::EmissionError::Mismatch
        ))
    ));
    writer.commit().unwrap();
    assert_eq!(family_rows(&fixture), before);
}
