use super::*;
use precision_binary_model::InputIdentity;
use precision_journal::{JournalError, NamespaceSource};
use precision_project_format::{EmissionMode, HashSink, emit_scoped};
use precision_resource_bounds::ScopedMemory;
use std::ops::ControlFlow;

/// The first claim `source` lists for `namespace`, under `binding` when one is given.
fn first_claim_page(
    journal: &Journal<RedbStore>,
    namespace: NamespaceId,
    source: NamespaceSource,
    binding: Option<InputIdentity>,
) -> precision_journal::ListingPage<InputIdentity, precision_claims::Claim> {
    let request = precision_journal::PayloadPageRequest::builder()
        .namespace(namespace)
        .source(source)
        .maybe_binding(binding)
        .limit(1)
        .build();
    journal
        .namespace_claims_page_from(&request)
        .unwrap()
        .continue_value()
        .expect("claims page completed")
        .unwrap()
}

#[test]
fn equal_payload_with_changed_attestation_refreshes_both_coincident_roles() {
    use crate::common::native_publication::{native_fixture, native_fixture_with_bounds};

    let project = Project::new();
    let first = native_fixture(&[0xc3]);
    let namespace = first.recipe.namespace().unwrap();
    let publish_fixture = |fixture: &crate::common::native_publication::NativeFixture| {
        let snapshot = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        let capability = project
            .journal
            .register_native_producer(fixture.recipe.clone())
            .unwrap();
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                snapshot.revision(),
                fixture.claims.clone(),
                fixture.certificate(&snapshot, &[]).unwrap(),
                fixture.qualification.clone(),
                &PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap()
            .continue_value()
            .expect("publication completed")
    };
    assert!(matches!(
        publish_fixture(&first),
        PublicationOutcome::Stored { .. }
    ));
    let before = summary(&project.journal, namespace);
    let initial = inspect(&project.journal, namespace, NamespaceSource::Observed);
    assert_eq!(
        initial,
        inspect(&project.journal, namespace, NamespaceSource::Confirmed)
    );
    let payload = first_claim_page(&project.journal, namespace, NamespaceSource::Observed, None);
    let confirmed_payload = first_claim_page(
        &project.journal,
        namespace,
        NamespaceSource::Confirmed,
        None,
    );
    let changed = ResourceBounds::builder()
        .pass_memory_bytes(u64::MAX)
        .build();
    let second = native_fixture_with_bounds(&[0xc3], &changed);
    assert_eq!(first.recipe, second.recipe);
    assert_eq!(first.claims, second.claims);
    assert!(matches!(
        publish_fixture(&second),
        PublicationOutcome::Stored { .. }
    ));
    assert_ne!(
        first.run.attestation().unwrap(),
        second.run.attestation().unwrap()
    );
    let after = summary(&project.journal, namespace);
    assert_eq!(after.content_digest, before.content_digest);
    assert_eq!(after.read_revision, before.read_revision);
    let observed = inspect(&project.journal, namespace, NamespaceSource::Observed);
    let confirmed = inspect(&project.journal, namespace, NamespaceSource::Confirmed);
    assert_eq!(observed, confirmed);
    assert_ne!(observed[1], initial[1]);
    assert_ne!(observed[2], initial[2]);
    let continued = first_claim_page(
        &project.journal,
        namespace,
        NamespaceSource::Observed,
        Some(payload.binding),
    );
    assert_eq!(continued.items, payload.items);
    let confirmed_continued = first_claim_page(
        &project.journal,
        namespace,
        NamespaceSource::Confirmed,
        Some(confirmed_payload.binding),
    );
    assert_eq!(confirmed_continued.items, confirmed_payload.items);
}

#[test]
fn public_metadata_inspection_preserves_exact_producing_fields_and_attestation_across_drift_and_restart()
 {
    let project = Project::new();
    let (namespace, first) = publish(&project.journal, "metadata-original", 0x20);
    assert!(matches!(first, PublicationOutcome::Stored { .. }));
    let original = summary(&project.journal, namespace);
    let (project, rows) = project.read_closed(all_table_rows);
    let original_raw = expected(&rows, namespace, original.content_digest);
    let confirmed = inspect(&project.journal, namespace, NamespaceSource::Confirmed);
    assert_eq!(confirmed, original_raw);

    let (same, next) = publish(&project.journal, "metadata-observed", 0x30);
    assert_eq!(same, namespace);
    assert!(matches!(next, PublicationOutcome::Excluded { .. }));
    let observed = summary(&project.journal, namespace);
    assert_ne!(observed.recipe, original.recipe);
    assert_ne!(observed.content_digest, original.content_digest);
    let (project, rows) = project.read_closed(all_table_rows);
    let actual = inspect(&project.journal, namespace, NamespaceSource::Observed);
    let retained = inspect(&project.journal, namespace, NamespaceSource::Confirmed);
    assert_eq!(actual, expected(&rows, namespace, observed.content_digest));
    assert_eq!(
        retained,
        expected(&rows, namespace, original.content_digest)
    );
    assert_ne!(actual[1], retained[1]);
    assert_eq!(&retained[1..], &confirmed[1..]);
    assert_eq!(actual[0], retained[0]);

    let project = project.reopened();
    assert_eq!(
        inspect(&project.journal, namespace, NamespaceSource::Confirmed),
        retained
    );
    assert_eq!(
        inspect(&project.journal, namespace, NamespaceSource::Observed),
        actual
    );
}

pub(super) fn inspect(
    journal: &Journal<RedbStore>,
    namespace: NamespaceId,
    role: NamespaceSource,
) -> [InputIdentity; 3] {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut actual = [None; 3];
    let checkpoints = std::cell::Cell::new(0);
    let outcome = journal
        .with_namespace_metadata_from(
            namespace,
            role,
            &memory,
            &|| {
                checkpoints.set(checkpoints.get() + 1);
                Ok(())
            },
            |source, checkpoint| {
                assert!(source.available());
                assert_eq!(source.source(), role);
                assert_eq!(source.namespace(), namespace);
                let mut digest = |index, value: &dyn precision_wire_model::WireValue| {
                    let _reservation = memory.reserve(size_of::<HashSink>() as u64).unwrap();
                    let mut sink = HashSink::new();
                    emit_scoped(value, EmissionMode::Record, &mut sink).unwrap();
                    actual[index] = Some(sink.finish());
                    Ok::<_, JournalError>(ControlFlow::Continue(()))
                };
                let ControlFlow::Continue(control) =
                    source.visit_control(checkpoint, |_, value| digest(0, value))?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                control?;
                let ControlFlow::Continue(production) =
                    source.visit_production(checkpoint, |_, value| digest(1, value))?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                production.unwrap()?;
                let ControlFlow::Continue(attestation) =
                    source.visit_attestation(checkpoint, |_, value| digest(2, value))?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                attestation.unwrap()?;
                Ok::<_, JournalError>(ControlFlow::Continue(()))
            },
        )
        .unwrap();
    assert!(matches!(outcome, ControlFlow::Continue(Ok(()))));
    assert!(checkpoints.get() > 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    actual.map(Option::unwrap)
}

fn expected(
    rows: &BTreeMap<String, Vec<KeyValue>>,
    namespace: NamespaceId,
    digest: InputIdentity,
) -> [InputIdentity; 3] {
    let records: Vec<_> = rows
        .iter()
        .filter(|(table, _)| table.starts_with("derived-namespaces-"))
        .flat_map(|(_, rows)| rows)
        .filter(|row| row.key().starts_with(namespace.identity().digest()))
        .collect();
    let control: Vec<_> = records
        .iter()
        .filter(|row| row.key().len() == LOGICAL_NAMESPACE_KEY_BYTES)
        .collect();
    assert_eq!(control.len(), 1);
    let production: Vec<_> = records.iter().filter(|row| row.key().len() == IMMUTABLE_SOURCE_KEY_BYTES
        && serde_json::from_slice::<serde_json::Value>(row.value()).unwrap()["content_digest"] == digest.to_string()).collect();
    assert_eq!(production.len(), 1);
    let attestation: Vec<_> = rows
        .iter()
        .filter(|(table, _)| table.starts_with("derived-attestations-"))
        .flat_map(|(_, rows)| rows)
        .filter(|row| row.key() == production[0].key())
        .collect();
    assert_eq!(attestation.len(), 1);
    [
        control[0].value(),
        production[0].value(),
        attestation[0].value(),
    ]
    .map(InputIdentity::of_content)
}
