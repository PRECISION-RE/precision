//! A record window of one evidence chunk: records from a start line, bounded by a limit, digest-verified over the
//! whole chunk, and failing only at the line that cannot be decoded.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture chunks are valid by construction"
)]

use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceEvidence, NamespaceId, NativeQualification, ReadCertificate};
use precision_project_format::{
    EvidenceFileError, StoredEvidence, decode_evidence_chunk_window, encode_evidence,
};
use precision_resource_bounds::ResourceBounds;

/// Records in the fixture chunk, one canonical line each.
const RECORD_COUNT: usize = 5;

fn record(index: usize) -> NamespaceEvidence {
    NamespaceEvidence {
        namespace: NamespaceId::new(InputIdentity::of_content(&index.to_le_bytes())),
        reads: ReadCertificate::new(Vec::new()),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: InputIdentity::of_content(b"window-mapping"),
            refusals: Vec::new(),
        },
    }
}

/// The single chunk of the fixture records, and its address.
fn fixture_chunk() -> (Vec<u8>, precision_claims::EvidenceAddress) {
    let records: Vec<_> = (0..RECORD_COUNT).map(record).collect();
    let encoded = encode_evidence(&records, &ResourceBounds::default()).unwrap();
    let chunk = encoded.chunks().first().unwrap().bytes().to_vec();
    let address = StoredEvidence::address_of(&chunk);
    (chunk, address)
}

#[test]
fn a_window_returns_its_records_and_reports_the_records_after_it() {
    let (bytes, address) = fixture_chunk();
    let bounds = ResourceBounds::default();
    let window = decode_evidence_chunk_window(address, &bytes, &bounds, 0, 2).unwrap();
    assert_eq!(window.records, vec![record(0), record(1)]);
    assert!(window.has_more);
}

#[test]
fn a_window_from_the_middle_ends_at_the_last_record_without_more() {
    let (bytes, address) = fixture_chunk();
    let bounds = ResourceBounds::default();
    let window = decode_evidence_chunk_window(address, &bytes, &bounds, 3, 10).unwrap();
    assert_eq!(window.records, vec![record(3), record(4)]);
    assert!(!window.has_more);
}

#[test]
fn a_window_past_the_last_record_is_empty() {
    let (bytes, address) = fixture_chunk();
    let bounds = ResourceBounds::default();
    let window = decode_evidence_chunk_window(address, &bytes, &bounds, RECORD_COUNT, 4).unwrap();
    assert_eq!(window.records.len(), 0);
    assert!(!window.has_more);
}

#[test]
fn a_chunk_under_another_address_is_refused_by_its_digest() {
    let (bytes, _) = fixture_chunk();
    let other = StoredEvidence::address_of(b"another chunk\n");
    let bounds = ResourceBounds::default();
    assert!(matches!(
        decode_evidence_chunk_window(other, &bytes, &bounds, 0, 1),
        Err(EvidenceFileError::Digest { .. })
    ));
}

#[test]
fn a_corrupt_line_fails_only_the_window_that_reaches_it() {
    let (mut bytes, _) = fixture_chunk();
    // The second line is replaced by a token that is not a record; the digest is then taken over the new bytes.
    let first_line_end = bytes.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    let mut corrupt = bytes[..first_line_end].to_vec();
    corrupt.extend_from_slice(b"not a record\n");
    bytes = corrupt;
    let address = StoredEvidence::address_of(&bytes);
    let bounds = ResourceBounds::default();
    let before = decode_evidence_chunk_window(address, &bytes, &bounds, 0, 1).unwrap();
    assert_eq!(before.records, vec![record(0)]);
    assert!(matches!(
        decode_evidence_chunk_window(address, &bytes, &bounds, 0, 2),
        Err(EvidenceFileError::Record { line: 2, .. })
    ));
}
