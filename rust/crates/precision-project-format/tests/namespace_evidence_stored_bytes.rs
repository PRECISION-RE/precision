//! Stored-bytes validation of the namespace evidence: a huge valid document, a duplicated member and a missing
//! member are validated from the source, as serde validates them.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{
    NamespaceEvidence, NamespaceId, NativeQualification, ReadCertificate, ReadObservation,
    ReadSelector,
};
use precision_project_format::{
    ByteSink, EmissionMode, EvidenceFileError, EvidenceRoot, RecordFileError, SourceDocument,
    StoredEvidence, decode_evidence_chunk, decode_evidence_chunk_window, emit_scoped,
    encode_evidence, encode_evidence_unbounded, encode_record, encode_verified_evidence,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_wire_model::{Projection, SourceModel};

/// Observations in the huge valid document: far more than one fixture record, so the source is long.
const HUGE_OBSERVATION_COUNT: usize = 4096;

/// Projects the constructed value of `text` as `Declared` and returns its canonical record emission.
fn projected_record<Declared: SourceModel>(text: &[u8]) -> Result<Vec<u8>, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    let outcome = document.with_model::<Declared, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        emitted = output.into_bytes();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(Projection::Completed) => Ok(emitted),
        Ok(Projection::Stopped) => Err("projection stopped".to_owned()),
        Err(error) => Err(format!("{error:?}")),
    }
}

fn evidence_with_observations(count: usize) -> NamespaceEvidence {
    let input = InputIdentity::of_content(b"input");
    // Distinct witnesses: identical observations would collapse in the canonical certificate.
    let observations = (0..count)
        .map(|index| {
            ReadObservation::builder()
                .selector(ReadSelector::Policy)
                .witness(InputIdentity::of_content(&index.to_le_bytes()))
                .build()
        })
        .collect();
    NamespaceEvidence {
        namespace: NamespaceId::new(input),
        reads: ReadCertificate::new(observations),
        qualification: NativeQualification {
            references: Vec::new(),
            return_reads: vec![VirtualAddress::new(1)],
            return_queries: Vec::new(),
            mapping: input,
            refusals: Vec::new(),
        },
    }
}

#[test]
fn a_huge_valid_document_projects_the_record_of_its_owned_value() {
    let owned = evidence_with_observations(HUGE_OBSERVATION_COUNT);
    let text = serde_json::to_string(&owned).unwrap();
    assert!(
        text.len() > HUGE_OBSERVATION_COUNT,
        "the document is long enough to stream"
    );
    let expected = encode_record(&owned).unwrap();
    assert_eq!(
        projected_record::<NamespaceEvidence>(text.as_bytes()),
        Ok(expected)
    );
}

#[test]
fn a_duplicated_member_is_refused_as_serde_refuses_it() {
    let owned = evidence_with_observations(0);
    let valid = serde_json::to_string(&owned).unwrap();
    let namespace = serde_json::to_string(&owned.namespace).unwrap();
    // The valid document opens with its namespace member; repeating that member first duplicates it.
    let duplicated = format!(r#"{{"namespace":{namespace},{}"#, &valid[1..]);
    assert!(
        serde_json::from_str::<NamespaceEvidence>(&duplicated).is_err(),
        "serde refuses the duplicated member"
    );
    assert!(
        projected_record::<NamespaceEvidence>(duplicated.as_bytes()).is_err(),
        "the source refuses the duplicated member"
    );
}

#[test]
fn a_missing_qualification_is_refused_as_missing() {
    let valid = serde_json::to_string(&evidence_with_observations(0)).unwrap();
    let without_qualification = valid
        .split(r#","qualification""#)
        .next()
        .unwrap()
        .to_owned()
        + "}";
    let refusal =
        projected_record::<NamespaceEvidence>(without_qualification.as_bytes()).unwrap_err();
    assert!(
        refusal.contains("Missing"),
        "a missing qualification is refused, got {refusal}"
    );
}

/// A nonempty tail after several complete blocks, with a certificate larger than a default record.
const SPLIT_OBSERVATIONS: usize = 3 * HUGE_OBSERVATION_COUNT + 1;

fn predecessor(record: &NamespaceEvidence) -> (StoredEvidence, StoredEvidence) {
    let mut line = encode_record(record).unwrap();
    line.push(b'\n');
    let chunk = StoredEvidence::of_bytes(line);
    let mut header = encode_record(&EvidenceRoot::new(vec![chunk.address()])).unwrap();
    header.push(b'\n');
    (StoredEvidence::of_bytes(header), chunk)
}

#[test]
fn an_oversized_namespace_counts_once_in_each_window_and_survives_lowered_write_limits() {
    let defaults = ResourceBounds::default();
    let records = [
        evidence_with_observations(1),
        evidence_with_observations(SPLIT_OBSERVATIONS),
        evidence_with_observations(2),
    ];
    let encoded = encode_evidence(&records, &defaults).unwrap();
    assert_eq!(encoded, encode_evidence_unbounded(&records).unwrap());
    assert_eq!(encoded.chunks().len(), 1);
    let chunk = &encoded.chunks()[0];
    let lowered = ResourceBounds::builder()
        .project_record_count(1)
        .project_record_size_bytes(1)
        .project_file_size_bytes(1)
        .build();
    assert_eq!(
        decode_evidence_chunk(chunk.address(), chunk.bytes(), &lowered).unwrap(),
        records
    );
    for (index, record) in records.iter().enumerate() {
        let page = decode_evidence_chunk_window(chunk.address(), chunk.bytes(), &lowered, index, 1)
            .unwrap();
        assert_eq!(page.records, std::slice::from_ref(record));
        assert_eq!(page.has_more, index + 1 < records.len());
    }
    let end =
        decode_evidence_chunk_window(chunk.address(), chunk.bytes(), &lowered, records.len(), 1)
            .unwrap();
    assert!(end.records.is_empty() && !end.has_more);
    let mut altered = chunk.bytes().to_vec();
    altered.pop();
    assert!(matches!(
        decode_evidence_chunk_window(chunk.address(), &altered, &lowered, 0, 1),
        Err(EvidenceFileError::Digest { .. })
    ));
}

#[test]
fn physical_continuations_obey_exact_count_line_and_file_bounds_on_write() {
    let records = [evidence_with_observations(SPLIT_OBSERVATIONS)];
    let encoded = encode_evidence_unbounded(&records).unwrap();
    let bytes = encoded.chunks()[0].bytes();
    let lines = str::from_utf8(bytes).unwrap().lines();
    let count = u64::try_from(lines.clone().count()).unwrap();
    assert!(count > 1);
    let longest = u64::try_from(lines.map(str::len).max().unwrap()).unwrap();
    let size = u64::try_from(bytes.len()).unwrap();
    let policy = |count, line, file| {
        ResourceBounds::builder()
            .project_record_count(count)
            .project_record_size_bytes(line)
            .project_file_size_bytes(file)
            .build()
    };
    assert_eq!(
        encode_evidence(&records, &policy(count, longest, size)).unwrap(),
        encoded
    );
    for (expected, bounds) in [
        (
            ResourceBound::ProjectRecordCount,
            policy(count - 1, longest, size),
        ),
        (
            ResourceBound::ProjectRecordSize,
            policy(count, longest - 1, size),
        ),
        (
            ResourceBound::ProjectFileSize,
            policy(count, longest, size - 1),
        ),
    ] {
        assert!(matches!(encode_evidence(&records, &bounds),
            Err(EvidenceFileError::Write(RecordFileError::Bound(ResourceBoundError::LimitReached {bound, ..})))
            if bound == expected
        ));
    }
}

#[test]
fn a_legacy_address_authenticates_the_same_content_for_a_new_bounded_write() {
    let small = evidence_with_observations(1);
    let (unchanged, _) = predecessor(&small);
    assert_eq!(
        encode_evidence_unbounded(&[small]).unwrap().root(),
        &unchanged
    );
    let large = evidence_with_observations(SPLIT_OBSERVATIONS);
    let (old, chunk) = predecessor(&large);
    let bounds = ResourceBounds::default();
    let records = std::slice::from_ref(&large);
    let split = encode_evidence(records, &bounds).unwrap();
    assert_ne!(split.root().address(), old.address());
    assert_eq!(
        decode_evidence_chunk(chunk.address(), chunk.bytes(), &bounds).unwrap(),
        records
    );
    let stored =
        precision_project_format::decode_evidence(old.address(), old.bytes(), &bounds, |address| {
            (chunk.address() == address).then(|| chunk.bytes().to_vec())
        })
        .unwrap();
    assert_eq!(stored, records);
    for policy in [None, Some(&bounds)] {
        assert_eq!(
            encode_verified_evidence(&large, old.address(), policy)
                .unwrap()
                .as_ref(),
            Some(&split)
        );
    }
    let narrow = ResourceBounds::builder().project_record_count(1).build();
    assert!(matches!(
        encode_verified_evidence(&large, old.address(), Some(&narrow)),
        Err(EvidenceFileError::Write(RecordFileError::Bound(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            }
        )))
    ));
    assert_eq!(
        encode_verified_evidence(&large, split.root().address(), Some(&bounds))
            .unwrap()
            .as_ref(),
        Some(&split)
    );
    assert!(
        encode_verified_evidence(&large, unchanged.address(), None)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_new_digest_does_not_make_missing_reordered_or_surplus_blocks_canonical() {
    let records = [evidence_with_observations(SPLIT_OBSERVATIONS)];
    let encoded = encode_evidence_unbounded(&records).unwrap();
    let text = str::from_utf8(encoded.chunks()[0].bytes()).unwrap();
    let lines: Vec<_> = text.lines().collect();
    let refused = |changed: Vec<&str>| {
        let chunk = StoredEvidence::of_bytes((changed.join("\n") + "\n").into_bytes());
        assert!(matches!(
            decode_evidence_chunk(chunk.address(), chunk.bytes(), &ResourceBounds::default()),
            Err(EvidenceFileError::Record { .. })
        ));
    };
    let mut short = lines.clone();
    short.pop();
    refused(short);
    let mut reordered = lines.clone();
    reordered.swap(1, 2);
    refused(reordered);
    let mut duplicate = lines.clone();
    duplicate[2] = duplicate[1];
    refused(duplicate);
    let mut extra = lines.clone();
    extra.push("[]");
    refused(extra);
    let mut empty = lines.clone();
    empty[1] = "[]";
    refused(empty);
    let mut inflated = lines;
    let mut header: serde_json::Value = serde_json::from_str(inflated[0]).unwrap();
    header["reads"] = serde_json::Value::from(u32::MAX);
    let header = String::from_utf8(encode_record(&header).unwrap()).unwrap();
    inflated[0] = &header;
    refused(inflated);
}
