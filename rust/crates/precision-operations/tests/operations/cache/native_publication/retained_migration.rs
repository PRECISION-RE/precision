//! Exercise the public project and operation paths after upgrading a copy of the last inline catalogue.

use std::fs;
use std::sync::{Arc, atomic::AtomicUsize};

use precision_binary_model::InputIdentity;
use precision_claims::{
    Claim, ConflictAcknowledgement, ConflictId, ExaminedNamespaceEntry, NamespaceId,
};
use precision_fixtures::import_thunk_image;
use precision_journal::constants::{CONFLICTS_TABLE, ENTITIES_TABLE, MANIFEST_KEY, MANIFEST_TABLE};
use precision_journal::{StoreSchemaAdmission, StoreSchemaVersion};
use precision_operations::{
    ConflictDetails, ConflictReviewState, NativeProducerError, OperationError, Operations,
    OperationsConfig,
};
use precision_project::{
    OpenAuthority, OpenOptions, OpenOutcome, OpenReport, Project, ReviewEvidenceIssue,
};
use precision_project_format::{
    ConflictFile, ConflictPath, EntityPath, EvidencePath, EvidenceRoot, ProjectFile,
    StoredEvidence, decode_evidence_root, decode_record, encode_record, replace_file,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead};
use precision_store_redb::RedbStore;
use precision_version_control_gix::GixVersionControl;

use super::super::support::{counting_parts, store_path};
use super::review_provenance::{acknowledged_examined_evidence, exclude_native_reference};
use crate::support::{TestOperations, Workspace, complete_status, human};

const STORE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../precision-journal/tests/fixtures/store-schema-0.0.4/state.redb"
));
const MINIMUM_STRING_CHARACTERS: u32 = 4;

/// Restore every canonical file from its original bytes. The capture has no merge reviews or evidence files.
fn restore(workspace: &Workspace) -> Vec<ConflictAcknowledgement> {
    let path = store_path(workspace);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, STORE).unwrap();
    let store = RedbStore::open(&path).unwrap();
    let reader = store.read().unwrap();
    let write = |path: String, bytes: &[u8]| {
        replace_file(&workspace.root().join(path), bytes).unwrap();
    };
    write(
        ProjectFile::manifest_path(),
        &reader.get(MANIFEST_TABLE, MANIFEST_KEY).unwrap().unwrap(),
    );
    for row in reader.scan_from(ENTITIES_TABLE, &[], usize::MAX).unwrap() {
        let line = row.value().split(|byte| *byte == b'\n').next().unwrap();
        let first: Claim = decode_record(line).unwrap();
        write(
            EntityPath::for_element(first.content().element()).relative_path(),
            row.value(),
        );
    }
    let mut reviews = Vec::new();
    for row in reader.scan_from(CONFLICTS_TABLE, &[], usize::MAX).unwrap() {
        let id: ConflictId = std::str::from_utf8(row.key()).unwrap().parse().unwrap();
        write(ConflictPath::for_conflict(id).relative_path(), row.value());
        let file = ConflictFile::parse(id, row.value(), &ResourceBounds::default()).unwrap();
        reviews.extend_from_slice(file.acknowledgements());
    }
    assert_eq!(reviews.len(), 3);
    reviews
}

/// Open the retained data through the same admission path as a newly loaded project.
fn open_with_report(workspace: &Workspace) -> (TestOperations, OpenReport) {
    let options = OpenOptions::builder().build();
    let authority = OpenAuthority::new(&options)
        .unwrap()
        .continue_value()
        .expect("opening admitted");
    let store = RedbStore::open(&store_path(workspace)).unwrap();
    let connector = GixVersionControl::open(workspace.root()).unwrap();
    let opened = Project::open_on(
        workspace.root(),
        store,
        connector,
        options,
        &authority.memory(),
        &|| authority.checkpoint(),
    )
    .unwrap()
    .continue_value()
    .expect("project opened");
    let OpenOutcome::Opened { project, report } = opened else {
        panic!("the disposable copy has only one writer");
    };
    assert!(report.rejected().is_empty(), "{:?}", report.rejected());
    let operations = Operations::builder()
        .project(*project)
        .context(authority.context())
        .parts(counting_parts(&Arc::new(AtomicUsize::new(0))))
        .config(OperationsConfig::builder().build())
        .build()
        .unwrap()
        .continue_value()
        .expect("operations opened");
    (operations, report)
}

fn open_target(workspace: &Workspace) -> TestOperations {
    let (operations, report) = open_with_report(workspace);
    assert!(
        report.review_evidence_issues().is_empty(),
        "{:?}",
        report.review_evidence_issues()
    );
    operations
}

fn history(operations: &TestOperations) -> Vec<ConflictDetails> {
    let history = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflicts listed");
    for details in &history {
        assert!(
            details.history_refusal().is_none(),
            "{:?}",
            details.history_refusal()
        );
    }
    history
}

fn assert_original_reviews(before: &[ConflictAcknowledgement], after: &[ConflictDetails]) {
    let visible = after
        .iter()
        .flat_map(ConflictDetails::reviews)
        .collect::<Vec<_>>();
    assert_eq!(before.len(), visible.len());
    for review in before {
        let mut matches = visible
            .iter()
            .filter(|item| item.acknowledgement() == review);
        let retained = matches.next().expect("the original review remains visible");
        assert!(matches.next().is_none(), "duplicated historical review");
        let expected = if review.analysis().is_some() {
            ConflictReviewState::Superseded
        } else {
            ConflictReviewState::Current
        };
        assert_eq!(retained.state(), expected);
    }
}

fn assert_preserved(original: &[ConflictDetails], after: &[ConflictDetails]) {
    for review in original.iter().flat_map(ConflictDetails::reviews) {
        let matching = after
            .iter()
            .flat_map(ConflictDetails::reviews)
            .filter(|retained| {
                retained.acknowledgement() == review.acknowledgement()
                    && retained.revision() == review.revision()
            });
        assert_eq!(matching.count(), 1);
    }
}

fn assert_previous_producer_refused(operations: &TestOperations, old: NamespaceId) {
    let before = complete_status(operations).unwrap();
    let results = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("one outcome for the retained selection");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].namespace, old);
    let refusal = results[0].outcome.as_ref().unwrap_err().as_ref();
    let selected = &before.selected[0].request.producer;
    assert!(
        matches!(
            refusal,
            OperationError::NativeProducer(NativeProducerError::ProducerChanged { expected, actual })
                if expected == selected && actual.name() == expected.name() && actual != expected
        ),
        "{refusal:?}"
    );
    let after = complete_status(operations).unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.catalog, before.catalog);
}

fn reselect(operations: &TestOperations, input: InputIdentity, old: NamespaceId) -> NamespaceId {
    let who = human("migration", "reviewer");
    let before = complete_status(operations).unwrap();
    operations
        .deselect_analysis(old, before.revision, &who)
        .unwrap()
        .continue_value()
        .expect("old recipe removed");
    let revision = complete_status(operations).unwrap().revision;
    operations
        .select_native_analysis(input, &[], MINIMUM_STRING_CHARACTERS, revision, &who)
        .unwrap()
        .continue_value()
        .expect("new recipe selected");
    let outcomes = operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    assert_eq!(outcomes.len(), 1);
    let result = &outcomes[0];
    result.outcome.as_ref().unwrap();
    assert_ne!(result.namespace, old);
    let after = complete_status(operations).unwrap();
    let claims = after.catalog.namespaces[&result.namespace]
        .claims()
        .unwrap();
    assert_ne!(claims, []);
    assert!(
        claims
            .iter()
            .all(|claim| claim.content().dependencies().is_empty())
    );
    result.namespace
}

#[test]
fn the_retained_choice_survives_reselection_without_duplicating_the_historical_review() {
    let workspace = Workspace::new();
    let captured = restore(&workspace);
    let operations = open_target(&workspace);
    let journal = operations.project().journal();
    assert!(
        matches!(journal.schema_admission(), StoreSchemaAdmission::Upgraded { from, .. }
        if *from == StoreSchemaVersion::new(0, 0, 4))
    );
    let original = history(&operations);
    assert_original_reviews(&captured, &original);
    let reviews = original
        .iter()
        .flat_map(ConflictDetails::reviews)
        .collect::<Vec<_>>();
    let resolution = reviews
        .iter()
        .find(|r| r.acknowledgement().resolution().is_some())
        .unwrap();
    let action = resolution.acknowledgement();
    let participant = action
        .claims()
        .iter()
        .find(|claim| !claim.content().dependencies().is_empty())
        .expect("legacy native participant");
    let last = journal.last_sequence().unwrap();
    operations
        .resolve_conflict(
            action.conflict().id(),
            resolution.revision(),
            precision_operations::ConflictResolutionChoice::PickClaim {
                claim: participant.id(),
            },
            &human("fixture-export", "bob"),
        )
        .unwrap()
        .continue_value()
        .expect("historical resolution repeated");
    assert_eq!(journal.last_sequence().unwrap(), last);

    let selected = complete_status(&operations).unwrap().selected;
    assert_eq!(selected.len(), 1);
    let bytes = import_thunk_image();
    let input = InputIdentity::of_content(&bytes);
    assert_eq!(participant.content().element().input(), Some(input));
    let path = workspace.root().join("reconstructed-native.exe");
    fs::write(&path, bytes).unwrap();
    operations
        .load_input(&path, &human("reconstruction-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("original input loaded");
    assert_previous_producer_refused(&operations, selected[0].namespace);
    reselect(&operations, input, selected[0].namespace);
    let after = history(&operations);
    assert_original_reviews(&captured, &after);
    assert_preserved(&original, &after);
}

/// A second identity lets this project acquire an unrelated review without changing the historical choice.
fn add_conflict(
    workspace: &Workspace,
    operations: &TestOperations,
    suffix: &str,
) -> (NamespaceId, Claim, ConflictDetails) {
    let mut image = import_thunk_image();
    image.extend_from_slice(suffix.as_bytes());
    let path = workspace.root().join(format!("{suffix}.exe"));
    fs::write(&path, image).unwrap();
    let who = human("migration", "reviewer");
    let input = operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("new input loaded")
        .image()
        .identity();
    let namespace = operations
        .produce_native(input, &[], MINIMUM_STRING_CHARACTERS)
        .unwrap()
        .continue_value()
        .expect("current native recipe produced")
        .namespace;
    let revision = complete_status(operations).unwrap().revision;
    operations
        .select_native_analysis(input, &[], MINIMUM_STRING_CHARACTERS, revision, &who)
        .unwrap()
        .continue_value()
        .expect("current recipe selected");
    let (original, details) = exclude_native_reference(operations, namespace);
    (namespace, original, details)
}

fn add_new_review(
    workspace: &Workspace,
    operations: &TestOperations,
    suffix: &str,
) -> (ConflictId, EvidencePath) {
    let (namespace, _, details) = add_conflict(workspace, operations, suffix);
    let examined = acknowledged_examined_evidence(
        operations,
        namespace,
        &details,
        &human("migration", "reviewer"),
    );
    let ExaminedNamespaceEntry::Referenced(reference) = &examined.namespaces[0] else {
        panic!("new review must reference stored evidence")
    };
    (details.id(), EvidencePath::for_address(reference.address))
}

#[test]
fn loss_of_a_new_evidence_file_keeps_the_older_inline_reviews_readable() {
    let workspace = Workspace::new();
    let captured = restore(&workspace);
    let operations = open_target(&workspace);
    let original = history(&operations);
    assert_original_reviews(&captured, &original);
    let (conflict, root) = add_new_review(&workspace, &operations, "another-input");
    let complete = history(&operations);
    assert_preserved(&original, &complete);
    let retained = operations
        .project()
        .journal()
        .namespace_evidence(root.address())
        .unwrap()
        .unwrap();
    operations.end_session().unwrap();
    drop(operations);

    let bytes = fs::read(workspace.root().join(root.relative_path())).unwrap();
    let record = decode_evidence_root(root.address(), &bytes, &ResourceBounds::default()).unwrap();
    let chunk = EvidencePath::for_address(*record.chunks().first().unwrap());
    for missing in [root, chunk] {
        let path = workspace.root().join(missing.relative_path());
        let original_bytes = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();

        let (operations, report) = open_with_report(&workspace);
        assert!(
            matches!(
                report.review_evidence_issues(),
                [ReviewEvidenceIssue::Unavailable { conflict: owner, line: 1, path: file }]
                    if *owner == conflict && *file == missing
            ),
            "{:?}",
            report.review_evidence_issues()
        );
        assert_preserved(&complete, &history(&operations));
        // A missing working file must not erase the copy held by the journal.
        assert_eq!(
            operations
                .project()
                .journal()
                .namespace_evidence(root.address())
                .unwrap()
                .as_ref(),
            Some(&retained)
        );
        assert!(!path.exists());
        drop(operations);

        replace_file(&path, &original_bytes).unwrap();
        let recovered = open_target(&workspace);
        assert_preserved(&complete, &history(&recovered));
    }
}

fn store_root(workspace: &Workspace, root: &EvidenceRoot) -> EvidencePath {
    let mut bytes = encode_record(root).unwrap();
    bytes.push(b'\n');
    let file = StoredEvidence::of_bytes(bytes);
    replace_file(
        &workspace.root().join(file.path().relative_path()),
        file.bytes(),
    )
    .unwrap();
    file.path()
}

/// The address is valid in each case. Its content must still match this particular review.
#[test]
fn a_foreign_empty_or_malformed_set_only_affects_the_review_using_it() {
    let workspace = Workspace::new();
    let captured = restore(&workspace);
    let operations = open_target(&workspace);
    assert_original_reviews(&captured, &history(&operations));
    let (conflict, original) = add_new_review(&workspace, &operations, "first");
    let (other, second) = add_new_review(&workspace, &operations, "second");
    assert_ne!(conflict, other);
    assert_ne!(original, second);
    let records = operations
        .project()
        .journal()
        .namespace_evidence(original.address())
        .unwrap()
        .unwrap();
    let digest = precision_project_format::namespace_evidence_digest(&records[0]).unwrap();
    operations.end_session().unwrap();
    drop(operations);
    let path = workspace
        .root()
        .join(ConflictPath::for_conflict(conflict).relative_path());
    let file = fs::read_to_string(&path).unwrap();
    let expected = original.address().identity().to_string();
    assert_eq!(file.matches(&expected).count(), 1);
    let empty = store_root(&workspace, &EvidenceRoot::new(Vec::new()));
    let malformed = store_root(&workspace, &EvidenceRoot::new(vec![second.address()]));
    for root in [second, empty, malformed] {
        let changed = file.replace(&expected, &root.address().identity().to_string());
        replace_file(&path, changed.as_bytes()).unwrap();
        let (operations, report) = open_with_report(&workspace);
        match report.review_evidence_issues() {
            [
                ReviewEvidenceIssue::Mismatch {
                    conflict: owner,
                    line: 1,
                    path,
                    ..
                },
            ] => {
                assert_ne!(root, malformed);
                assert_eq!((*owner, *path), (conflict, root));
            }
            [
                ReviewEvidenceIssue::Chunk {
                    conflict: owner,
                    line: 1,
                    path,
                    ..
                },
            ] => {
                assert_eq!(root, malformed);
                assert_eq!((*owner, *path), (conflict, second));
            }
            issues => panic!("expected exactly one issue for {root:?}, got {issues:?}"),
        }
        let after = history(&operations);
        let unaffected = after.iter().find(|details| details.id() == other).unwrap();
        assert_eq!(unaffected.reviews().len(), 1);
        assert_eq!(
            unaffected.reviews()[0].state(),
            ConflictReviewState::Current
        );
        drop(operations);
    }
    let changed = file.replace(
        &digest.identity().to_string(),
        &InputIdentity::of_content(b"different evidence").to_string(),
    );
    assert_ne!(changed, file);
    replace_file(&path, changed.as_bytes()).unwrap();
    let (operations, report) = open_with_report(&workspace);
    assert!(
        matches!(report.review_evidence_issues(),
        [ReviewEvidenceIssue::Mismatch {conflict: owner, line: 1, path, ..}]
        if *owner == conflict && *path == original),
        "{:?}",
        report.review_evidence_issues()
    );
    drop(operations);
    replace_file(&path, file.as_bytes()).unwrap();
    drop(open_target(&workspace));
}

#[test]
fn a_later_human_review_keeps_the_evidence_of_its_participant() {
    let workspace = Workspace::new();
    let captured = restore(&workspace);
    let operations = open_target(&workspace);
    assert_original_reviews(&captured, &history(&operations));
    let (namespace, original, first) = add_conflict(&workspace, &operations, "later-review");
    let who = human("native-choice", "bob");
    let current = first.current().unwrap();
    let analysis = current.evidence().analysis().unwrap();
    let ExaminedNamespaceEntry::Referenced(reference) = &analysis.namespaces[0] else {
        panic!("the native participant has stored evidence")
    };
    let root = EvidencePath::for_address(reference.address);
    operations
        .resolve_conflict(
            first.id(),
            current.revision(),
            precision_operations::ConflictResolutionChoice::PickClaim {
                claim: original.id(),
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("native claim selected");
    let status = complete_status(&operations).unwrap();
    operations
        .deselect_analysis(namespace, status.revision, &who)
        .unwrap()
        .continue_value()
        .expect("only human decisions remain");
    let precision_claims::FactValue::CrossReferences { assertion } = original.content().value()
    else {
        panic!("expected a cross-reference decision")
    };
    let other = human("new-human", "carol");
    operations
        .decide_fact(
            original.content().element(),
            precision_claims::FactValue::CrossReferences {
                assertion: precision_claims::ReferenceAssertion::builder()
                    .reference(assertion.reference())
                    .membership(precision_claims::Membership::Excluded)
                    .build(),
            },
            &other,
        )
        .unwrap()
        .continue_value()
        .expect("opposite human decision");
    let history = history(&operations);
    let later = history
        .iter()
        .find(|details| {
            details.id() != first.id()
                && details.current().is_some_and(|item| {
                    item.evidence()
                        .claims()
                        .iter()
                        .any(|claim| claim.content().element() == original.content().element())
                })
        })
        .expect("the two human participants disagree");
    let evidence = later.current().unwrap();
    assert!(evidence.evidence().analysis().is_none());
    assert!(evidence.evidence().claims().iter().any(|claim| {
        claim
            .content()
            .decision()
            .and_then(precision_claims::ClaimDecision::analysis)
            == Some(analysis)
    }));
    operations
        .acknowledge_conflict(later.id(), evidence.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("human review recorded");
    operations.end_session().unwrap();
    drop(operations);
    fs::remove_file(workspace.root().join(root.relative_path())).unwrap();
    let (_operations, report) = open_with_report(&workspace);
    let mut affected = report
        .review_evidence_issues()
        .iter()
        .map(|issue| {
            let ReviewEvidenceIssue::Unavailable {
                conflict,
                line: 1,
                path,
            } = issue
            else {
                panic!("unexpected evidence failure {issue:?}")
            };
            assert_eq!(*path, root);
            *conflict
        })
        .collect::<Vec<_>>();
    affected.sort_unstable();
    let mut expected = [first.id(), later.id()];
    expected.sort_unstable();
    assert_eq!(affected, expected);
}
