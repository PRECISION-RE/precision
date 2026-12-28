//! Content-addressed evidence files: merge by their one content per path, and chunked records read by address.

use std::cell::Cell;

use precision_binary_model::InputIdentity;
use precision_claims::{
    EvidenceAddress, NamespaceEvidence, NamespaceId, NativeQualification, ReadCertificate,
};
use precision_project_format::constants::EVIDENCE_RECORDS_PER_CHUNK;
use precision_project_format::{
    EncodedEvidence, EvidenceFileError, EvidencePath, FileMerge, MergeError, ProjectFile,
    ProjectManifest, RejectionReason, StoredEvidence, TreeReader, decode_evidence,
    decode_evidence_chunk, encode_evidence, namespace_evidence_digest, replace_file,
};
use precision_resource_bounds::ResourceBounds;

fn evidence_path() -> String {
    EvidencePath::for_address(EvidenceAddress::new(InputIdentity::of_content(
        b"evidence chunk",
    )))
    .relative_path()
}

#[test]
fn equal_versions_of_one_evidence_file_merge_to_that_content() {
    let path = evidence_path();
    let merged = FileMerge::merge(
        &path,
        b"",
        b"stored evidence\n",
        b"stored evidence\n",
        &ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(merged.bytes(), b"stored evidence\n");
}

#[test]
fn an_evidence_file_present_in_one_version_is_kept() {
    let path = evidence_path();
    for (ours, theirs) in [
        (b"".as_slice(), b"stored evidence\n".as_slice()),
        (b"stored evidence\n", b""),
    ] {
        let merged =
            FileMerge::merge(&path, b"", ours, theirs, &ResourceBounds::default()).unwrap();
        assert_eq!(merged.bytes(), b"stored evidence\n");
    }
}

#[test]
fn differing_bytes_at_one_evidence_path_refuse_the_merge() {
    let path = evidence_path();
    let refused = FileMerge::merge(
        &path,
        b"",
        b"stored evidence\n",
        b"altered evidence\n",
        &ResourceBounds::default(),
    );
    assert!(matches!(
        refused,
        Err(MergeError::EvidenceVersionsDiffer { path: named }) if named == path
    ));
}

fn record(index: u64) -> NamespaceEvidence {
    NamespaceEvidence {
        namespace: NamespaceId::new(InputIdentity::of_content(&index.to_le_bytes())),
        reads: ReadCertificate::new(Vec::new()),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: InputIdentity::of_content(b"chunked-mapping"),
            refusals: Vec::new(),
        },
    }
}

fn records(count: u64) -> Vec<NamespaceEvidence> {
    (0..count).map(record).collect()
}

fn chunk_count(count: u64) -> u64 {
    count.div_ceil(u64::try_from(EVIDENCE_RECORDS_PER_CHUNK).unwrap())
}

fn encode(count: u64) -> EncodedEvidence {
    encode_evidence(&records(count), &ResourceBounds::default()).unwrap()
}

fn fetch_from(encoded: &EncodedEvidence) -> impl FnMut(EvidenceAddress) -> Option<Vec<u8>> + '_ {
    move |address| {
        encoded
            .chunks()
            .iter()
            .find(|chunk| chunk.address() == address)
            .map(|chunk| chunk.bytes().to_vec())
    }
}

#[test]
fn a_chunk_of_the_fixed_size_is_one_file_and_one_more_record_starts_a_second() {
    let full = u64::try_from(EVIDENCE_RECORDS_PER_CHUNK).unwrap();
    assert_eq!(encode(full).chunks().len(), 1);
    assert_eq!(encode(full + 1).chunks().len(), 2);
}

#[test]
fn the_file_count_grows_with_the_chunk_count_and_nothing_else() {
    let full = u64::try_from(EVIDENCE_RECORDS_PER_CHUNK).unwrap();
    for count in [0, 1, full, full + 1, 3 * full] {
        let encoded = encode(count);
        assert_eq!(encoded.chunks().len() as u64, chunk_count(count));
        assert_eq!(encoded.files().count() as u64, chunk_count(count) + 1);
    }
}

#[test]
fn a_round_trip_reads_every_record_in_order_with_its_digest() {
    let count = 2 * u64::try_from(EVIDENCE_RECORDS_PER_CHUNK).unwrap() + 5;
    let encoded = encode(count);
    let original = records(count);
    let decoded = decode_evidence(
        encoded.root().address(),
        encoded.root().bytes(),
        &ResourceBounds::default(),
        fetch_from(&encoded),
    )
    .unwrap();
    assert_eq!(decoded, original);
    for (read, written) in decoded.iter().zip(&original) {
        assert_eq!(
            namespace_evidence_digest(read).unwrap(),
            namespace_evidence_digest(written).unwrap()
        );
    }
}

#[test]
fn a_tampered_chunk_is_refused_and_the_other_chunks_still_read() {
    let full = u64::try_from(EVIDENCE_RECORDS_PER_CHUNK).unwrap();
    let encoded = encode(2 * full + 1);
    let chunks = encoded.chunks();
    let mut tampered = chunks[1].bytes().to_vec();
    tampered[0] ^= 0x01;
    assert!(matches!(
        decode_evidence_chunk(chunks[1].address(), &tampered, &ResourceBounds::default()),
        Err(EvidenceFileError::Digest { .. })
    ));
    assert_eq!(
        decode_evidence_chunk(
            chunks[0].address(),
            chunks[0].bytes(),
            &ResourceBounds::default()
        )
        .unwrap()
        .len(),
        EVIDENCE_RECORDS_PER_CHUNK
    );
    assert_eq!(
        decode_evidence_chunk(
            chunks[2].address(),
            chunks[2].bytes(),
            &ResourceBounds::default()
        )
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn a_truncated_chunk_is_refused_by_its_address() {
    let encoded = encode(1);
    let chunk = &encoded.chunks()[0];
    let bytes = chunk.bytes();
    assert!(matches!(
        decode_evidence_chunk(
            chunk.address(),
            &bytes[..bytes.len() - 1],
            &ResourceBounds::default()
        ),
        Err(EvidenceFileError::Digest { .. })
    ));
}

#[test]
fn a_tampered_root_is_refused_before_any_chunk_is_fetched() {
    let encoded = encode(EVIDENCE_RECORDS_PER_CHUNK as u64 + 1);
    let mut root = encoded.root().bytes().to_vec();
    root[2] ^= 0x01;
    let fetches = Cell::new(0_u32);
    let refused = decode_evidence(
        encoded.root().address(),
        &root,
        &ResourceBounds::default(),
        |_| {
            fetches.set(fetches.get() + 1);
            None
        },
    );
    assert!(matches!(refused, Err(EvidenceFileError::Digest { .. })));
    assert_eq!(fetches.get(), 0);
}

#[test]
fn a_chunk_the_root_lists_but_no_store_holds_is_missing() {
    let encoded = encode(1);
    let refused = decode_evidence(
        encoded.root().address(),
        encoded.root().bytes(),
        &ResourceBounds::default(),
        |_| None,
    );
    assert!(matches!(refused, Err(EvidenceFileError::Missing { .. })));
}

#[test]
fn a_chunk_above_a_lowered_record_size_is_refused_at_write() {
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(10)
        .build();
    assert!(matches!(
        encode_evidence(&records(1), &bounds),
        Err(EvidenceFileError::Write(_))
    ));
}

#[test]
fn a_chunk_stays_readable_under_a_record_size_lowered_after_admission() {
    let encoded = encode(1);
    let chunk = &encoded.chunks()[0];
    let lowered = ResourceBounds::builder()
        .project_record_size_bytes(1)
        .build();
    assert_eq!(
        decode_evidence_chunk(chunk.address(), chunk.bytes(), &lowered)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_chunk_above_the_pass_memory_bound_is_refused_on_read() {
    let encoded = encode(1);
    let chunk = &encoded.chunks()[0];
    let lowered = ResourceBounds::builder().pass_memory_bytes(1).build();
    assert!(matches!(
        decode_evidence_chunk(chunk.address(), chunk.bytes(), &lowered),
        Err(EvidenceFileError::Read { .. })
    ));
}

fn tree_with_manifest() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let manifest = ProjectManifest::builder().build().to_bytes().unwrap();
    replace_file(&root.path().join(ProjectFile::manifest_path()), &manifest).unwrap();
    root
}

#[test]
fn an_evidence_file_whose_bytes_hash_to_its_path_is_imported_as_evidence() {
    let root = tree_with_manifest();
    let stored = StoredEvidence::of_bytes(b"stored evidence bytes\n".to_vec());
    replace_file(
        &root.path().join(stored.path().relative_path()),
        stored.bytes(),
    )
    .unwrap();

    let import = TreeReader::new(&ResourceBounds::default())
        .read(root.path())
        .unwrap();

    assert!(import.rejected().is_empty());
    assert_eq!(
        import.evidence().get(&stored.path()),
        Some(&stored.bytes().to_vec())
    );
}

#[test]
fn an_evidence_file_whose_bytes_do_not_hash_to_its_path_is_refused_by_name() {
    let root = tree_with_manifest();
    let address = EvidenceAddress::new(InputIdentity::of_content(b"named-by-its-path"));
    let relative = EvidencePath::for_address(address).relative_path();
    replace_file(&root.path().join(&relative), b"other evidence bytes\n").unwrap();

    let import = TreeReader::new(&ResourceBounds::default())
        .read(root.path())
        .unwrap();

    assert!(import.evidence().is_empty());
    let [rejected] = import.rejected() else {
        panic!("exactly one rejected file expected");
    };
    assert_eq!(rejected.path(), relative);
    assert!(matches!(rejected.reason(), RejectionReason::EvidenceDigest));
}
