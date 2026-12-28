use std::ops::ControlFlow;

use precision_binary_model::VirtualAddress;
use precision_claims::{
    NativeQualificationRefusal, NativeReference, NativeReturnQuery, ReadObservation,
};
use precision_project_format::encode_record;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreWriter};

use super::ObservedRows;
use crate::derived::storage::RowKind;
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::editions::tests::item_fixture::{all_kinds_candidate, item_fixture};
use crate::{JournalError, NamespaceState};

#[test]
fn owned_inspection_reads_all_observed_kinds_without_inventing_a_confirmed_digest() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let expected = all_kinds_candidate();
    let std::ops::ControlFlow::Continue(rows) = ObservedRows::read(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("observed validation stopped");
    };
    assert_eq!(rows.claims(&reader).unwrap(), expected.claims);
    assert_eq!(
        rows.ordinals::<ReadObservation>(&reader, RowKind::Read)
            .unwrap(),
        expected.reads.observations()
    );
    let expected = expected.qualification.unwrap();
    assert_eq!(
        rows.ordinals::<NativeReference>(&reader, RowKind::Reference)
            .unwrap(),
        expected.references
    );
    assert_eq!(
        rows.ordinals::<VirtualAddress>(&reader, RowKind::ReturnRead)
            .unwrap(),
        expected.return_reads
    );
    assert_eq!(
        rows.ordinals::<NativeReturnQuery>(&reader, RowKind::ReturnQuery)
            .unwrap(),
        expected.return_queries
    );
    assert_eq!(
        rows.ordinals::<NativeQualificationRefusal>(&reader, RowKind::Refusal)
            .unwrap(),
        expected.refusals
    );
    let ControlFlow::Continue(header) = super::super::read_namespace_metadata(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    assert_eq!(header.content_digest, fixture.digest);
    assert_eq!(header.confirmed_content_digest, None);
    assert!(matches!(
        super::super::read_observed_attestation(
            &reader,
            &fixture.tables,
            fixture.source.namespace,
            &memory
        )
        .unwrap(),
        ControlFlow::Continue(Some(_))
    ));
    assert!(matches!(header.state, NamespaceState::Pending { .. }));
    drop(rows);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);

    drop(reader);
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            fixture.source.namespace.identity().digest(),
            &encode_record(&NamespaceControl {
                observed: fixture.source.edition,
                confirmed: Some(fixture.source.edition),
                state: NamespaceState::Current,
            })
            .unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let ControlFlow::Continue(header) = super::super::read_namespace_metadata(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
    )
    .unwrap() else {
        panic!("unexpected stop")
    };
    assert_eq!(header.confirmed_content_digest, Some(fixture.digest));
    assert!(matches!(header.state, NamespaceState::Current));
}

#[test]
fn observed_validation_does_not_admit_after_an_earlier_typed_stop() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let stopped = ObservedRows::read(
            &reader,
            &fixture.tables,
            fixture.source.namespace,
            &memory,
            &mut || panic!("checkpoint after the earlier stop"),
        )
        .unwrap();
        assert!(stopped.is_break());
        assert_eq!(memory.retained_bytes(), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn observed_validation_preserves_the_original_checkpoint_refusal_and_releases_grants() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut checkpoints = 0;
    let result = ObservedRows::read(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut || {
            checkpoints += 1;
            if checkpoints == 1 {
                return Ok(());
            }
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                },
            ))
        },
    );
    assert!(matches!(
        result,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 7,
                attempted: 8,
            }
        ))
    ));
    assert_eq!(checkpoints, 2);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
