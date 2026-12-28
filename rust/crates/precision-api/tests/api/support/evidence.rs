use crate::support::human;
use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceEvidence, NamespaceId, NativeQualification, ReadCertificate};
use precision_fixtures::ProjectDirectory;
use precision_journal::Journal;
use precision_project_format::{TreeReader, encode_evidence, replace_file};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;

/// Import multi-chunk evidence through the project tree and return the stored namespace order.
pub(crate) fn stored_evidence<S: Store>(
    directory: &ProjectDirectory,
    journal: &Journal<S>,
) -> (String, Vec<String>) {
    let count = precision_project_format::constants::EVIDENCE_RECORDS_PER_CHUNK + 3;
    let records: Vec<_> = (0..count).map(namespace_evidence).collect();
    let address = import_evidence(directory, journal, &records);
    (
        address,
        records
            .into_iter()
            .map(|record| record.namespace.identity().to_string())
            .collect(),
    )
}

pub(crate) fn namespace_evidence(index: usize) -> NamespaceEvidence {
    NamespaceEvidence {
        namespace: NamespaceId::new(InputIdentity::of_content(&index.to_le_bytes())),
        reads: ReadCertificate::new(Vec::new()),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: InputIdentity::of_content(b"evidence-paging-mapping"),
            refusals: Vec::new(),
        },
    }
}

pub(crate) fn import_evidence<S: Store>(
    directory: &ProjectDirectory,
    journal: &Journal<S>,
    records: &[NamespaceEvidence],
) -> String {
    let bounds = ResourceBounds::default();
    let encoded = encode_evidence(records, &bounds).unwrap();
    for file in encoded.files() {
        replace_file(
            &directory.root().join(file.path().relative_path()),
            file.bytes(),
        )
        .unwrap();
    }
    let tree = TreeReader::new(&bounds).read(directory.root()).unwrap();
    let who = human("evidence-import", "alice");
    journal
        .import_external(
            &tree,
            None,
            precision_attribution::TrackingLevel::Complete.project(&who),
        )
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let address = encoded.root().address();
    let held = journal.namespace_evidence(address).unwrap().unwrap();
    assert_eq!(held, records);
    address.identity().to_string()
}
