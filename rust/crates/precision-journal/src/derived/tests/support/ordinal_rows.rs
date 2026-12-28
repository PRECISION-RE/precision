use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    CrossReferenceKind, NativeQualificationRefusal, NativeReference, NativeReturnQuery,
    ReadObservation, ReadSelector,
};
use precision_project_format::encode_record;

use crate::derived::storage::RowKind;

/// A reference model with the supplied original byte vector.
pub(crate) fn reference_with_bytes(bytes: Vec<u8>) -> NativeReference {
    NativeReference::builder()
        .input(InputIdentity::of_content(b"input"))
        .instruction(VirtualAddress::new(4096))
        .source(StageAddress::FileImage(FileOffset::new(64)))
        .target(StageAddress::FileImage(FileOffset::new(128)))
        .kind(CrossReferenceKind::Call)
        .bytes(bytes)
        .build()
}

/// Canonical records of every ordinal item kind.
pub(crate) fn ordinal_rows() -> [(RowKind, Vec<u8>); 5] {
    [
        (
            RowKind::Read,
            encode_record(
                &ReadObservation::builder()
                    .selector(ReadSelector::Policy)
                    .witness(InputIdentity::of_content(b"observed policy"))
                    .build(),
            )
            .unwrap(),
        ),
        (
            RowKind::Reference,
            encode_record(&reference_with_bytes(vec![0xe8, 0, 0, 0, 0])).unwrap(),
        ),
        (
            RowKind::ReturnRead,
            encode_record(&VirtualAddress::new(4096)).unwrap(),
        ),
        (
            RowKind::ReturnQuery,
            encode_record(
                &NativeReturnQuery::builder()
                    .selector(ReadSelector::Policy)
                    .suppressed(false)
                    .build(),
            )
            .unwrap(),
        ),
        (
            RowKind::Refusal,
            encode_record(&NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(4096),
            })
            .unwrap(),
        ),
    ]
}
