//! Evidence files that arrive in the tree are held by the journal and read back by their address.

use precision_attribution::TrackingLevel;
use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceEvidence, NamespaceId, NativeQualification, ReadCertificate};
use precision_journal::{AppendOutcome, EvidencePosition};
use precision_project_format::constants::EVIDENCE_RECORDS_PER_CHUNK;
use precision_project_format::{TreeReader, encode_evidence, replace_file};
use precision_resource_bounds::ResourceBounds;

use crate::common::{Project, attribution};

mod checkpoint;

fn evidence() -> NamespaceEvidence {
    NamespaceEvidence {
        namespace: NamespaceId::new(InputIdentity::of_content(b"imported-namespace")),
        reads: ReadCertificate::new(Vec::new()),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: InputIdentity::of_content(b"imported-mapping"),
            refusals: Vec::new(),
        },
    }
}

#[test]
fn an_evidence_file_that_arrives_in_the_tree_is_held_and_read_back_by_its_address() {
    let project = Project::new();
    let bounds = ResourceBounds::default();
    let encoded = encode_evidence(&[evidence()], &bounds).unwrap();
    for file in encoded.files() {
        replace_file(
            &project.root().join(file.path().relative_path()),
            file.bytes(),
        )
        .unwrap();
    }
    let root = encoded.root().address();
    let tree = TreeReader::new(&bounds).read(&project.root()).unwrap();
    assert!(tree.rejected().is_empty());
    let outcome = project
        .journal
        .import_external(
            &tree,
            None,
            attribution(TrackingLevel::Complete, "vcs", "external"),
        )
        .unwrap()
        .continue_value()
        .expect("import completed");
    assert!(matches!(outcome, AppendOutcome::Committed { .. }));
    let held = project.journal.namespace_evidence(root).unwrap().unwrap();
    assert_eq!(held, vec![evidence()]);
}

fn record(index: usize) -> NamespaceEvidence {
    NamespaceEvidence {
        namespace: NamespaceId::new(InputIdentity::of_content(&index.to_le_bytes())),
        reads: ReadCertificate::new(Vec::new()),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: InputIdentity::of_content(b"paged-mapping"),
            refusals: Vec::new(),
        },
    }
}

/// A real three-chunk import shared by page, window and store-read checks.
pub(crate) fn import_chunks(
    project: &Project,
) -> (
    Vec<NamespaceEvidence>,
    precision_project_format::EncodedEvidence,
) {
    let bounds = ResourceBounds::default();
    let records: Vec<NamespaceEvidence> =
        (0..=2 * EVIDENCE_RECORDS_PER_CHUNK).map(record).collect();
    let encoded = encode_evidence(&records, &bounds).unwrap();
    import_files(project, &encoded, &bounds);
    (records, encoded)
}

fn import_files(
    project: &Project,
    encoded: &precision_project_format::EncodedEvidence,
    bounds: &ResourceBounds,
) {
    for file in encoded.files() {
        replace_file(
            &project.root().join(file.path().relative_path()),
            file.bytes(),
        )
        .unwrap();
    }
    let tree = TreeReader::new(bounds).read(&project.root()).unwrap();
    project
        .journal
        .import_external(
            &tree,
            None,
            attribution(TrackingLevel::Complete, "vcs", "external"),
        )
        .unwrap()
        .continue_value()
        .expect("import completed");
}

#[test]
fn an_imported_root_and_its_chunks_enter_the_checkpoint_tree_at_their_own_sequence() {
    use precision_project_format::ProjectFile;
    let project = Project::new();
    let before = project.journal.last_sequence().unwrap();
    let (_, encoded) = import_chunks(&project);
    let at = project.journal.last_sequence().unwrap();
    assert_ne!(before, at);
    let reopened = project.reopened();
    let earlier = reopened.journal.tree_through(before).unwrap();
    let current = reopened.journal.tree_through(at).unwrap();
    assert_eq!(current.len(), earlier.len() + encoded.files().count());
    for file in encoded.files() {
        let path = ProjectFile::Evidence(file.path());
        assert!(!earlier.contains_key(&path));
        assert_eq!(current[&path], file.bytes());
    }
}

#[test]
fn an_evidence_set_pages_through_its_chunks_in_order() {
    let project = Project::new();
    let (records, encoded) = import_chunks(&project);
    let root = encoded.root().address();

    let mut held = Vec::new();
    let mut chunk = 0;
    loop {
        let page = project
            .journal
            .namespace_evidence_page(root, chunk)
            .unwrap()
            .continue_value()
            .expect("evidence page completed")
            .unwrap();
        held.extend_from_slice(page.records());
        match page.next_chunk() {
            Some(next) => chunk = next,
            None => break,
        }
    }
    assert_eq!(held, records);
    assert_eq!(chunk, 2);
    assert_eq!(
        project
            .journal
            .namespace_evidence_page(root, chunk + 1)
            .unwrap()
            .continue_value()
            .expect("evidence page completed"),
        None
    );
}

#[test]
fn a_root_whose_chunk_is_absent_refuses_only_its_own_evidence() {
    let project = Project::new();
    let bounds = ResourceBounds::default();
    let damaged = encode_evidence(&[record(0)], &bounds).unwrap();
    let intact = encode_evidence(&[record(1)], &bounds).unwrap();
    replace_file(
        &project.root().join(damaged.root().path().relative_path()),
        damaged.root().bytes(),
    )
    .unwrap();
    for file in intact.files() {
        replace_file(
            &project.root().join(file.path().relative_path()),
            file.bytes(),
        )
        .unwrap();
    }
    let tree = TreeReader::new(&bounds).read(&project.root()).unwrap();
    assert!(matches!(
        project
            .journal
            .import_external(
                &tree,
                None,
                attribution(TrackingLevel::Complete, "vcs", "external")
            )
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Committed { .. }
    ));
    // A reference alone does not add a file. An incomplete external import can still be checkpointed.
    let at = project.journal.last_sequence().unwrap();
    let snapshot = project.journal.tree_through(at).unwrap();
    assert_eq!(
        snapshot[&precision_project_format::ProjectFile::Evidence(damaged.root().path())],
        damaged.root().bytes()
    );
    for missing in damaged.chunks() {
        assert!(
            !snapshot.contains_key(&precision_project_format::ProjectFile::Evidence(
                missing.path()
            ))
        );
    }
    assert!(matches!(
        project
            .journal
            .namespace_evidence_page(damaged.root().address(), 0),
        Err(precision_journal::JournalError::EvidenceFile(
            precision_project_format::EvidenceFileError::Missing { .. }
        ))
    ));
    assert_eq!(
        project
            .journal
            .namespace_evidence(intact.root().address())
            .unwrap()
            .unwrap(),
        vec![record(1)]
    );
}

#[test]
fn a_record_window_resumes_after_its_last_position_across_chunks() {
    const WINDOW: usize = 7;
    let project = Project::new();
    let (records, encoded) = import_chunks(&project);
    let root = encoded.root().address();

    for record in [usize::MAX, EVIDENCE_RECORDS_PER_CHUNK - 1] {
        let next = project
            .journal
            .namespace_evidence_window(root, Some(EvidencePosition { chunk: 0, record }), 1)
            .unwrap()
            .continue_value()
            .unwrap()
            .unwrap();
        assert_eq!(
            next,
            vec![(
                EvidencePosition {
                    chunk: 1,
                    record: 0
                },
                records[EVIDENCE_RECORDS_PER_CHUNK].clone(),
            )]
        );
    }
    let mut held = Vec::new();
    let mut after = None;
    loop {
        let window = project
            .journal
            .namespace_evidence_window(root, after, WINDOW)
            .unwrap()
            .continue_value()
            .expect("evidence window completed")
            .unwrap();
        let full = window.len() == WINDOW;
        if let Some((last, _)) = window.last() {
            after = Some(*last);
        }
        held.extend(window);
        if !full {
            break;
        }
    }
    let evidence: Vec<NamespaceEvidence> = held.iter().map(|(_, record)| record.clone()).collect();
    assert_eq!(evidence, records);
    for (index, (position, _)) in held.iter().enumerate() {
        assert_eq!(
            *position,
            EvidencePosition {
                chunk: index / EVIDENCE_RECORDS_PER_CHUNK,
                record: index % EVIDENCE_RECORDS_PER_CHUNK,
            },
            "record {index} is named by its chunk and its logical index"
        );
    }
}
