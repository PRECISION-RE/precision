//! Namespace evidence: the legacy inline form is byte-stable and its content digest follows the content.

use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    ExaminedNamespace, NamespaceEvidence, NamespaceId, NativeQualification,
    NativeQualificationRefusal, NativeReference, ReadCertificate,
};
use precision_journal_model::{AnalysisRevision, Sequence};
use precision_project_format::{
    decode_record, encode_evidence, encode_evidence_unbounded, encode_record,
    namespace_evidence_digest,
};
use precision_resource_bounds::ResourceBounds;

fn evidence() -> NamespaceEvidence {
    NamespaceEvidence {
        namespace: NamespaceId::new(InputIdentity::of_content(b"evidence-namespace")),
        reads: ReadCertificate::new(Vec::new()),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: InputIdentity::of_content(b"evidence-mapping"),
            refusals: Vec::new(),
        },
    }
}

#[test]
fn an_inline_examined_namespace_round_trips_byte_identically() {
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .derived(Sequence::NONE)
        .incarnation(InputIdentity::of_content(b"evidence-store"))
        .view(InputIdentity::of_content(b"evidence-view"))
        .build();
    let reference = NativeReference::builder()
        .input(InputIdentity::of_content(b"evidence-input"))
        .instruction(VirtualAddress::new(1))
        .source(StageAddress::FileImage(FileOffset::new(1)))
        .target(StageAddress::FileImage(FileOffset::new(2)))
        .kind(precision_claims::CrossReferenceKind::Call)
        .bytes(vec![0xe8, 0, 0, 0, 0])
        .build();
    let legacy = ExaminedNamespace::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(
            b"evidence-recipe",
        )))
        .read_revision(revision)
        .reads(ReadCertificate::new(Vec::new()))
        .references(vec![reference])
        .build();
    let bytes = encode_record(&legacy).unwrap();
    let decoded: ExaminedNamespace = decode_record(&bytes).unwrap();
    assert_eq!(decoded, legacy);
    assert_eq!(encode_record(&decoded).unwrap(), bytes);
}

#[test]
fn equal_content_has_one_digest_across_a_record_round_trip() {
    let original = evidence();
    let digest = namespace_evidence_digest(&original).unwrap();
    let record = encode_record(&original).unwrap();
    let decoded: NamespaceEvidence = decode_record(&record).unwrap();
    assert_eq!(decoded, original);
    assert_eq!(namespace_evidence_digest(&decoded).unwrap(), digest);
}

#[test]
fn a_refusal_only_change_gives_a_different_digest() {
    let original = evidence();
    let mut refused = original.clone();
    refused
        .qualification
        .refusals
        .push(NativeQualificationRefusal::UnprovenRoot {
            address: VirtualAddress::new(9),
        });
    assert_ne!(
        namespace_evidence_digest(&original).unwrap(),
        namespace_evidence_digest(&refused).unwrap()
    );
}

#[test]
fn the_root_address_of_one_content_does_not_depend_on_the_write_bounds() {
    let records = [evidence()];
    let bounded = encode_evidence(&records, &ResourceBounds::default()).unwrap();
    let unbounded = encode_evidence_unbounded(&records).unwrap();
    assert_eq!(unbounded.root().address(), bounded.root().address());
    assert_eq!(unbounded.files().count(), bounded.files().count());
}
