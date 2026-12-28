use precision_binary_model::InputIdentity;
use precision_project_format::encode_record;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use super::super::control::NamespaceControl;
use super::super::location::EditionLocation;
use super::production_fixture::production;
use crate::derived::FamilyTables;
use crate::schema::FamilyGeneration;
use crate::{NamespaceState, PendingCause};

pub(in crate::derived::storage::editions) struct Fixture {
    pub(in crate::derived::storage::editions) _directory: tempfile::TempDir,
    pub(in crate::derived::storage::editions) store: RedbStore,
    pub(in crate::derived::storage::editions) tables: FamilyTables,
    pub(in crate::derived::storage::editions) observed: EditionLocation,
    pub(in crate::derived::storage::editions) confirmed: EditionLocation,
    pub(in crate::derived::storage::editions) observed_digest: InputIdentity,
    pub(in crate::derived::storage::editions) confirmed_digest: InputIdentity,
    pub(in crate::derived::storage::editions) observed_current: bool,
}

pub(in crate::derived::storage::editions) fn fixture(
    frozen_inputs: usize,
    coincident: bool,
) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("edition-source.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let mut confirmed = production(frozen_inputs);
    let confirmed_attestation = b"{}";
    confirmed.producing_attestation = Some(InputIdentity::of_content(confirmed_attestation));
    let mut observed = confirmed.clone();
    let observed_attestation: precision_resource_bounds::RunAttestation = serde_json::from_value(
        serde_json::json!({precision_resource_bounds::ResourceBound::PassMemory.name(): "16384"}),
    )
    .unwrap();
    let observed_attestation =
        precision_project_format::encode_identity(&observed_attestation).unwrap();
    if !coincident {
        observed.content_digest = InputIdentity::of_content(b"complete observed item framing");
        observed.producing_attestation = Some(InputIdentity::of_content(&observed_attestation));
    }
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let confirmed_location = EditionLocation {
        namespace: confirmed.namespace,
        edition: confirmed.identity_in(&memory).unwrap(),
    };
    let observed_location = EditionLocation {
        namespace: observed.namespace,
        edition: observed.identity_in(&memory).unwrap(),
    };
    let control = NamespaceControl {
        observed: observed_location.edition,
        confirmed: Some(confirmed_location.edition),
        state: if coincident {
            NamespaceState::Current
        } else {
            NamespaceState::Pending {
                cause: PendingCause::Drift {
                    confirmed: confirmed.content_digest,
                    observed: observed.content_digest,
                },
            }
        },
    };
    let mut writer = store.write().unwrap();
    for (location, production) in [
        (confirmed_location, &confirmed),
        (observed_location, &observed),
    ] {
        let bytes = encode_record(production).unwrap();
        if frozen_inputs > 0 {
            assert!(bytes.len() > 16_384);
        }
        writer
            .put(tables.namespaces().unwrap(), &location.key(), &bytes)
            .unwrap();
        let capacities = if location == observed_location && !coincident {
            observed_attestation.as_slice()
        } else {
            confirmed_attestation
        };
        writer
            .put(tables.attestations().unwrap(), &location.key(), capacities)
            .unwrap();
    }
    writer
        .put(
            tables.namespaces().unwrap(),
            confirmed.namespace.identity().digest(),
            &encode_record(&control).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    Fixture {
        _directory: directory,
        store,
        tables,
        observed: observed_location,
        confirmed: confirmed_location,
        observed_digest: observed.content_digest,
        confirmed_digest: confirmed.content_digest,
        observed_current: coincident,
    }
}
