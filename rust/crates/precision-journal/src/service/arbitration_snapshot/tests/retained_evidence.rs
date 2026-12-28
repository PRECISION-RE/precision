//! A retained single-line memo survives equal publication and can be acknowledged at today's bounds.

use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_binary_model::InputIdentity;
use precision_claims::{
    ExaminedNamespaceEntry, NamespaceEvidence, ReadCertificate, ReadObservation, ReadSelector,
};
use precision_project_format::{EvidenceRoot, StoredEvidence, decode_evidence, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::Store;

use super::conflict_with_production;
use crate::derived::{CatalogNamespace, NamespaceEvidenceMemo};
use crate::service::derived_publication::{candidate_evidence, keeps_content};
use crate::service::reviews::changes_for_snapshot;
use crate::{ConflictReviewRequest, DerivedNamespace, JournalError};

/// Enough distinct witnesses for the original canonical line to exceed the default record size.
const WITNESSES: usize = 12_289;

fn predecessor() -> (
    DerivedNamespace,
    NamespaceEvidence,
    StoredEvidence,
    StoredEvidence,
) {
    let mut production = crate::derived::all_kinds_candidate();
    production.claims.truncate(1);
    let namespace = production.recipe.namespace().unwrap();
    production.reads = ReadCertificate::new(
        (0..WITNESSES)
            .map(|index| {
                ReadObservation::builder()
                    .selector(ReadSelector::Policy)
                    .witness(InputIdentity::of_content(&index.to_le_bytes()))
                    .build()
            })
            .collect(),
    );
    let record = NamespaceEvidence {
        namespace,
        reads: production.reads.clone(),
        qualification: production.qualification.clone().unwrap(),
    };
    let mut body = encode_record(&record).unwrap();
    assert!(body.len() as u64 > ResourceBounds::default().limit(ResourceBound::ProjectRecordSize));
    body.push(b'\n');
    let chunk = StoredEvidence::of_bytes(body);
    let mut header = encode_record(&EvidenceRoot::new(vec![chunk.address()])).unwrap();
    header.push(b'\n');
    let root = StoredEvidence::of_bytes(header);
    let memo = NamespaceEvidenceMemo::of(namespace, &record.reads, &record.qualification).unwrap();
    assert_ne!(memo.address(), root.address());
    let mut original = serde_json::to_value(memo).unwrap();
    original["address"] = serde_json::to_value(root.address()).unwrap();
    production.evidence = Some(serde_json::from_value(original).unwrap());
    (production, record, root, chunk)
}

#[test]
fn unchanged_publication_keeps_the_old_memo_and_review_writes_current_files() {
    let (mut production, record, root, chunk) = predecessor();
    let namespace = record.namespace;
    let previous = CatalogNamespace::from_full(namespace, production.clone()).unwrap();
    production.evidence = None;
    let candidate = CatalogNamespace::from_full(namespace, production.clone()).unwrap();
    let unchanged = keeps_content(&previous, &candidate);
    assert!(unchanged);
    production.evidence =
        candidate_evidence(namespace, &candidate, Some(&previous), unchanged).unwrap();
    assert_eq!(production.evidence.unwrap().address(), root.address());
    let (snapshot, _, claim, _) = conflict_with_production(production);
    let listed = snapshot
        .current_conflicts()
        .unwrap()
        .continue_value()
        .unwrap();
    let current = listed
        .iter()
        .find(|item| item.conflict().claims().contains(&claim.id()))
        .unwrap();
    let analysis = current.analysis().unwrap();
    let ExaminedNamespaceEntry::Referenced(reference) = &analysis.namespaces[0] else {
        panic!("a current namespace has a referenced memo")
    };
    assert_eq!(reference.address, root.address());
    let (_directory, journal) = crate::derived::test_project();
    let reader = journal.store.read().unwrap();
    let who = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new("review-test").unwrap(),
    ));
    let bounds = ResourceBounds::default();
    let review = |evidence| {
        let request = ConflictReviewRequest::builder()
            .conflict(current.conflict().clone())
            .policy(current.policy().clone())
            .analysis(evidence)
            .build();
        changes_for_snapshot(&reader, &snapshot, &[request], &who, &bounds)
    };
    let changes = review(analysis.clone()).unwrap().continue_value().unwrap();
    let file = changes.conflicts[0].after_file().unwrap();
    let saved = &file.acknowledgements()[0];
    let ExaminedNamespaceEntry::Referenced(stored) = &saved.analysis().unwrap().namespaces[0]
    else {
        panic!("a new acknowledgement refers to stored evidence")
    };
    assert_ne!(stored.address, root.address());
    assert_eq!(stored.digest, reference.digest);
    assert_eq!(
        precision_project_format::ConflictReviewRevision::of_acknowledgement(saved).unwrap(),
        current.review_revision().unwrap(),
    );
    let find = |address| {
        changes
            .evidence
            .iter()
            .find(|change| change.address() == address)
    };
    let written = decode_evidence(
        stored.address,
        find(stored.address).unwrap().bytes(),
        &bounds,
        |address| find(address).map(|file| file.bytes().to_vec()),
    )
    .unwrap();
    assert_eq!(written, std::slice::from_ref(&record));
    assert_eq!(
        snapshot
            .current_evidence(root.address())
            .unwrap()
            .continue_value()
            .unwrap()
            .as_ref(),
        Some(&record)
    );
    let former = decode_evidence(root.address(), root.bytes(), &bounds, |address| {
        (address == chunk.address()).then(|| chunk.bytes().to_vec())
    })
    .unwrap();
    assert_eq!(former, written);

    let mut wrong = analysis.clone();
    let ExaminedNamespaceEntry::Referenced(unrelated) = &mut wrong.namespaces[0] else {
        panic!("the listed record must be a reference")
    };
    unrelated.address = chunk.address();
    assert!(matches!(
        review(wrong),
        Err(JournalError::ConflictReviewAnalysisChanged { .. })
    ));
}

fn picked_claim(
    current: &crate::CurrentConflictEvidence,
    original: &precision_claims::Claim,
    who: &TrackedAttribution,
    bounds: &ResourceBounds,
) -> ConflictReviewRequest {
    use precision_claims::{
        Claim, ClaimContent, ClaimDecision, ConflictResolutionAction, EvidenceClass, SourceClass,
    };

    let decision = ClaimDecision::builder()
        .conflict(current.conflict().id())
        .maybe_member(current.conflict().member())
        .predecessors(current.conflict().claims().to_vec())
        .maybe_analysis(current.analysis().cloned())
        .build()
        .unwrap();
    let content = ClaimContent::builder()
        .bounds(bounds)
        .element(original.content().element())
        .value(original.content().value().clone())
        .source(SourceClass::HumanDecision)
        .producer(original.content().producer().clone())
        .attribution(who.clone())
        .evidence(EvidenceClass::Exact)
        .maybe_decision(Some(decision))
        .build()
        .unwrap();
    ConflictReviewRequest::builder()
        .conflict(current.conflict().clone())
        .policy(current.policy().clone())
        .maybe_analysis(current.analysis().cloned())
        .resolution(ConflictResolutionAction::Claims {
            claims: vec![Claim::new(content)],
        })
        .build()
}

#[test]
fn picking_a_claim_binds_the_decision_to_the_written_root_and_repeats_after_reopen() {
    use precision_claims::ConflictResolutionAction;
    use precision_store::StoreWriter;
    use precision_store_redb::RedbStore;

    let (production, record, root, _) = predecessor();
    let (snapshot, _, claim, _) = conflict_with_production(production);
    let listed = snapshot
        .current_conflicts()
        .unwrap()
        .continue_value()
        .unwrap();
    let listing = listed
        .iter()
        .find(|item| item.conflict().claims().contains(&claim.id()))
        .unwrap();
    let id = listing.conflict().id();
    let current = snapshot
        .conflict_for_resolution(id)
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
    assert_eq!(
        current.review_revision().unwrap(),
        listing.review_revision().unwrap()
    );
    assert_eq!(current.evidence_files(), []);
    let who = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new("review-test").unwrap(),
    ));
    let bounds = ResourceBounds::default();
    let request = picked_claim(&current, &claim, &who, &bounds);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("review.redb");
    let store = RedbStore::open(&path).unwrap();
    let requests = std::slice::from_ref(&request);
    let changes = changes_for_snapshot(&store.read().unwrap(), &snapshot, requests, &who, &bounds)
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(changes.edits.len(), 1);
    let file = changes.conflicts[0].after_file().unwrap();
    let mut writer = store.write().unwrap();
    for change in &changes.evidence {
        assert!(
            crate::tables::add_evidence(&mut writer, change.address(), change.bytes()).unwrap()
        );
    }
    crate::tables::write_conflict(&mut writer, &file, &bounds).unwrap();
    writer.commit().unwrap();
    drop(store);

    let reopened = RedbStore::open(&path).unwrap();
    let reader = reopened.read().unwrap();
    let saved = crate::tables::read_conflict(&reader, id, &bounds).unwrap();
    assert_eq!(saved, file);
    let review = &saved.acknowledgements()[0];
    let Some(ConflictResolutionAction::Claims { claims }) = review.resolution() else {
        panic!("a picked participant produces a human claim");
    };
    assert_eq!(
        claims[0].content().decision().unwrap().analysis(),
        review.analysis()
    );
    let ExaminedNamespaceEntry::Referenced(reference) = &review.analysis().unwrap().namespaces[0]
    else {
        panic!("the decision carries the verified file reference");
    };
    assert_ne!(reference.address, root.address());
    let stored = |address| crate::tables::read_evidence(&reader, address, <[u8]>::to_vec).unwrap();
    let held = decode_evidence(
        reference.address,
        &stored(reference.address).unwrap(),
        &bounds,
        stored,
    )
    .unwrap();
    assert_eq!(held, vec![record]);
    let repeated = changes_for_snapshot(&reader, &snapshot, requests, &who, &bounds)
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(repeated.conflicts, []);
    assert_eq!(repeated.edits, []);
    assert_eq!(repeated.evidence, []);
}
