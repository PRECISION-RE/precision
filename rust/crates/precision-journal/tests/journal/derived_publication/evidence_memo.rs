//! The evidence address belongs to its exact immutable production and can be read under a lowered record bound.

use super::support::{native_selectors, only_production_key, publish_unselected, select_request};
use crate::common::Project;
use crate::common::native_publication::native_fixture;
use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceEvidence};
use precision_journal::{DerivedError, JournalError, PublicationResources};
use precision_project_format::encode_evidence_unbounded;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

/// Publishes the native fixture under a selection; returns the project and the evidence it published.
fn published_project() -> (Project, NamespaceEvidence) {
    let fixture = native_fixture(&[0xc3]);
    let project = Project::new();
    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let reads = fixture
        .certificate(&before, &native_selectors(&fixture.qualification))
        .unwrap();
    let published = NamespaceEvidence {
        namespace: fixture.recipe.namespace().unwrap(),
        reads: precision_claims::ReadCertificate::new(reads.observations().to_vec()),
        qualification: fixture.qualification.clone(),
    };
    project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed");
    (project, published)
}

fn address_of(evidence: &NamespaceEvidence) -> precision_claims::EvidenceAddress {
    encode_evidence_unbounded(std::slice::from_ref(evidence))
        .unwrap()
        .root()
        .address()
}

#[test]
fn a_stored_evidence_address_names_the_published_content_after_a_restart() {
    let (project, published) = published_project();
    let address = address_of(&published);
    let project = project.reopened();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.current_evidence(address).unwrap(),
        std::ops::ControlFlow::Continue(Some(published))
    );
}

#[test]
fn a_listing_reads_the_stored_evidence_under_a_lowered_record_bound() {
    let (project, published) = published_project();
    let address = address_of(&published);
    let project = project.reopened_with_bounds(
        ResourceBounds::builder()
            .project_record_size_bytes(1)
            .build(),
    );
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.current_evidence(address).unwrap(),
        std::ops::ControlFlow::Continue(Some(published))
    );
}

/// The stored bytes with the one occurrence of `from` replaced by `to`, of the same length.
fn replace_once(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let text = std::str::from_utf8(bytes).unwrap();
    assert_eq!(text.matches(from).count(), 1);
    text.replacen(from, to, 1).into_bytes()
}

#[test]
fn changing_the_producing_evidence_pointer_fences_its_namespace_on_reopen() {
    let (project, published) = published_project();
    let (neighbor, _) = publish_unselected(&project.journal, &[0x90, 0xc3]);
    let address = address_of(&published);
    let tampered = EvidenceAddress::new(InputIdentity::of_content(b"tampered evidence address"));
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    let store = RedbStore::open(&path).unwrap();
    let table = TableName::new("derived-namespaces-g1").unwrap();
    let reader = store.read().unwrap();
    let key = only_production_key(&reader, published.namespace.identity().digest());
    let header = reader.get(table, &key).unwrap().unwrap();
    drop(reader);
    let value = replace_once(
        &header,
        &address.identity().to_string(),
        &tampered.identity().to_string(),
    );
    let mut writer = store.write().unwrap();
    writer.put(table, &key, &value).unwrap();
    writer.commit().unwrap();
    drop(store);
    let before = crate::common::stored_rows(&directory);
    let journal = crate::common::open_journal(
        RedbStore::open(&path).unwrap(),
        directory.path(),
        ResourceBounds::default(),
    )
    .unwrap()
    .continue_value()
    .expect("open completed");
    let isolations = journal.family_isolations();
    let [isolation] = isolations.as_slice() else {
        panic!("the changed producing bytes must be isolated: {isolations:?}");
    };
    let [fence] = isolation.fenced.as_slice() else {
        panic!("the changed pointer names a single namespace");
    };
    assert_eq!(fence.namespace, published.namespace);
    assert_eq!(
        isolation.advance.sealed,
        [] as [precision_journal::FamilyGeneration; 0]
    );
    assert!(matches!(
        &*fence.cause,
        JournalError::Derived(DerivedError::StoredRow(_))
    ));
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(
        snapshot.current_evidence(tampered).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        snapshot.namespace_state(neighbor),
        Some(&precision_journal::NamespaceState::Current)
    );
    drop(snapshot);
    drop(journal);
    let after = crate::common::stored_rows(&directory);
    for (role, rows) in before
        .iter()
        .filter(|(role, _)| role.starts_with("derived-") && role.ends_with("-g1"))
    {
        assert_eq!(after.get(role), Some(rows), "{role}");
    }
}
