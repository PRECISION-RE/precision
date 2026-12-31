use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_project_format::{EvidencePath, ProjectFile, StoredEvidence};

use crate::entry::{EvidenceChange, JournalEntry, OperationKind};
use crate::{JournalError, Sequence};

/// Bytes another program wrote where an evidence file goes.
const OTHER_BYTES: &[u8] = b"not the evidence\n";

#[test]
fn an_evidence_file_holding_other_bytes_refuses_an_entry_before_it_is_committed() {
    let (_directory, journal) = crate::derived::test_project();
    let added = EvidenceChange::added(&StoredEvidence::of_bytes(b"the evidence\n".to_vec()));
    let file = ProjectFile::Evidence(EvidencePath::for_address(added.address()));
    let path = journal.path_of(file).unwrap().to_path_buf();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, OTHER_BYTES).unwrap();
    let entry = JournalEntry::builder()
        .sequence(Sequence::new(1))
        .attribution(TrackedAttribution::Minimal(MinimalAttribution::new(
            ClientName::new("evidence-test").unwrap(),
        )))
        .operation(OperationKind::Edit)
        .changes(Vec::new())
        .evidence(vec![added])
        .build();

    let error = journal.check_pre_images(&entry).unwrap_err();

    assert!(
        matches!(&error, JournalError::PreImageDiverged(divergence) if divergence.file == file),
        "{error:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), OTHER_BYTES);
}
