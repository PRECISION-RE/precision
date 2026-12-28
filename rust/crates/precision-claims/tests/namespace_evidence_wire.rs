//! Complete namespace evidence traversal through the actual qualification declarations.

use precision_binary_model::{
    ByteCount, DecodeError, FileOffset, InputIdentity, InstructionEncodingError, StageAddress,
    StageMappingError, VirtualAddress,
};
use precision_claims::{
    CrossReferenceKind, NamespaceEvidence, NamespaceId, NativeQualification,
    NativeQualificationRefusal, NativeReference, NativeReturnQuery, ReadCertificate,
    ReadObservation, ReadSelector,
};

mod wire_support;
use wire_support::assert_root;

fn refusals(address: VirtualAddress) -> Vec<NativeQualificationRefusal> {
    let file = FileOffset::new(0x1000);
    vec![
        NativeQualificationRefusal::UnprovenRoot { address },
        NativeQualificationRefusal::Decode {
            address,
            source: DecodeError::Encoding(InstructionEncodingError::Empty {
                offset: ByteCount::new(3),
            }),
        },
        NativeQualificationRefusal::Mapping {
            address,
            source: StageMappingError::EmptySegment,
        },
        NativeQualificationRefusal::InvalidLength {
            address,
            length: 5,
            available: usize::MAX,
        },
        NativeQualificationRefusal::AddressOverflow { address, length: 2 },
        NativeQualificationRefusal::PresentationOnly { address },
        NativeQualificationRefusal::Immediate {
            address,
            target: VirtualAddress::new(0x2000),
        },
        NativeQualificationRefusal::NotExecutable { address },
        NativeQualificationRefusal::Noncontiguous {
            address,
            first: file,
            last: FileOffset::new(0x1fff),
            length: 4,
        },
        NativeQualificationRefusal::BackingUnavailable {
            address,
            file_offset: file,
            length: 4,
        },
        NativeQualificationRefusal::BackingMismatch {
            address,
            file_offset: file,
            length: 4,
        },
    ]
}

#[test]
fn every_refusal_branch_matches_the_serde_spelling() {
    for refusal in refusals(VirtualAddress::new(0x40_1000)) {
        assert_root(&refusal, &serde_json::to_value(&refusal).unwrap());
    }
}

#[test]
fn complete_namespace_evidence_matches_the_serde_spelling() {
    let input = InputIdentity::of_content(b"actual input");
    let mapping = InputIdentity::of_content(b"actual mapping");
    let reference = NativeReference::builder()
        .input(input)
        .instruction(VirtualAddress::new(0x40_1000))
        .source(StageAddress::FileImage(FileOffset::new(0x1000)))
        .target(StageAddress::FileImage(FileOffset::new(0x2000)))
        .kind(CrossReferenceKind::Call)
        .bytes(vec![0xE8, 0, 0, 0, 0])
        .build();
    let qualification = NativeQualification {
        references: vec![reference],
        return_reads: vec![
            VirtualAddress::new(0x40_1000),
            VirtualAddress::new(u64::MAX),
        ],
        return_queries: vec![
            NativeReturnQuery::builder()
                .selector(ReadSelector::Policy)
                .suppressed(true)
                .build(),
        ],
        mapping,
        refusals: refusals(VirtualAddress::new(0x40_2000)),
    };
    let evidence = NamespaceEvidence {
        namespace: NamespaceId::new(input),
        reads: ReadCertificate::new(vec![
            ReadObservation::builder()
                .selector(ReadSelector::Policy)
                .witness(mapping)
                .build(),
        ]),
        qualification,
    };
    assert_root(&evidence, &serde_json::to_value(&evidence).unwrap());
}
