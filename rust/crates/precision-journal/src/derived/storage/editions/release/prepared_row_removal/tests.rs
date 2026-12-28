use super::*;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::tests::item_fixture::large_comment_claim;
use crate::schema::{FamilyGeneration, FamilyRole};
use precision_attribution::{AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, Element, EvidenceClass, FactValue, NameRole, NamespaceId, Producer,
    ProducerName, ProducerVersion, SourceClass, SymbolName,
};
use precision_project_format::{encode_identity, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

const WORKSPACE_BYTES: u64 = 16 * 1024;
const SIBLING_BYTES: u64 = 32;
const CLAIM_COUNT: u64 = 40;

fn location() -> EditionLocation {
    EditionLocation {
        namespace: NamespaceId::new(InputIdentity::of_content(b"release-source")),
        edition: EditionIdentity::new(InputIdentity::of_content(b"complete-producing-envelope")),
    }
}

fn claim(address: u64) -> Claim {
    let record = precision_attribution::AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .build();
    Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(address)),
            ))
            .value(FactValue::Name {
                name: SymbolName::new("name").unwrap(),
                role: NameRole::Primary,
            })
            .source(SourceClass::DebugInformation)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    )
}

/// Independently framed physical item, owner and element rows for the actual immutable source.
fn rows(source: EditionLocation, claim: &Claim) -> [(FamilyRole, Vec<u8>, Vec<u8>); 3] {
    let mut item = source.key().to_vec();
    item.push(1);
    item.extend_from_slice(claim.id().digest());
    let mut owner = claim.id().digest().to_vec();
    owner.extend_from_slice(&source.key());
    let encoded = encode_identity(&claim.content().element()).unwrap();
    let mut element = u32::try_from(encoded.len()).unwrap().to_be_bytes().to_vec();
    element.extend_from_slice(&encoded);
    element.extend_from_slice(&source.key());
    element.extend_from_slice(claim.id().digest());
    [
        (FamilyRole::Items, item, encode_record(claim).unwrap()),
        (FamilyRole::Owners, owner, Vec::new()),
        (FamilyRole::Elements, element, Vec::new()),
    ]
}

#[test]
fn release_row_keys_keep_original_boundary_and_remove_a_claim_larger_than_the_borrowed_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("release-large.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let source = location();
    let large = rows(source, &large_comment_claim());
    assert!(large[0].2.len() as u64 > WORKSPACE_BYTES);
    let independent = rows(source, &claim(9));
    let mut writer = store.write().unwrap();
    for (role, key, value) in large.iter().chain(&independent) {
        writer
            .put(tables.table(*role).unwrap(), key, value)
            .unwrap();
    }
    writer.commit().unwrap();
    let required = size_of::<PreparedRowRemoval<'_, '_, ResourceBounds>>() as u64;
    let limit = SIBLING_BYTES + required - 1;
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let refused =
        PreparedRowRemoval::prepare(&large[0].1, &large[0].2, source, &memory, &|| Ok(()));
    assert!(
        matches!(refused, Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory, limit: actual_limit, attempted,
    }))) if actual_limit == limit && attempted == SIBLING_BYTES + required)
    );
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let mut writer = store.write().unwrap();
    let ControlFlow::Continue(prepared) =
        PreparedRowRemoval::prepare(&large[0].1, &large[0].2, source, &memory, &|| Ok(())).unwrap()
    else {
        panic!("unexpected stop")
    };
    assert!(memory.retained_bytes() > SIBLING_BYTES);
    let removed = prepared.delete(&mut writer, &tables).unwrap();
    assert_eq!(removed.deleted, large.len() as u64);
    assert_eq!(
        removed.removed,
        large
            .iter()
            .map(|(_, key, value)| (key.len() + value.len()) as u64)
            .sum::<u64>()
    );
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    for (role, key, _) in &large {
        assert!(
            reader
                .get(tables.table(*role).unwrap(), key)
                .unwrap()
                .is_none()
        );
    }
    for (role, key, value) in &independent {
        assert_eq!(
            reader
                .get(tables.table(*role).unwrap(), key)
                .unwrap()
                .as_deref(),
            Some(value.as_slice())
        );
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn forty_departing_claims_release_each_item_and_both_indexes_without_gathering_historical_values() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("release-forty.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let source = location();
    let claims: Vec<_> = (1..=CLAIM_COUNT)
        .map(|address| rows(source, &claim(address)))
        .collect();
    let mut writer = store.write().unwrap();
    for group in &claims {
        for (role, key, value) in group {
            writer
                .put(tables.table(*role).unwrap(), key, value)
                .unwrap();
        }
    }
    writer.commit().unwrap();
    let recording = crate::derived::tests::support::RecordingAdmission {
        bounds: ResourceBounds::builder()
            .pass_memory_bytes(WORKSPACE_BYTES)
            .build(),
        peak: std::cell::Cell::new(0),
    };
    let memory = ScopedMemory::new(&recording);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let mut writer = store.write().unwrap();
    let mut removed = RemovedRows::default();
    for group in &claims {
        let ControlFlow::Continue(prepared) =
            PreparedRowRemoval::prepare(&group[0].1, &group[0].2, source, &memory, &|| Ok(()))
                .unwrap()
        else {
            panic!("unexpected stop")
        };
        assert!(memory.retained_bytes() > SIBLING_BYTES);
        removed = removed
            .combined(prepared.delete(&mut writer, &tables).unwrap())
            .unwrap();
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    }
    assert_eq!(removed.deleted, CLAIM_COUNT * 3);
    writer.commit().unwrap();
    for role in [FamilyRole::Items, FamilyRole::Owners, FamilyRole::Elements] {
        assert_eq!(
            store
                .read()
                .unwrap()
                .scan_from(tables.table(role).unwrap(), &[], usize::MAX)
                .unwrap(),
            []
        );
    }
    assert!(recording.peak.get() <= WORKSPACE_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
