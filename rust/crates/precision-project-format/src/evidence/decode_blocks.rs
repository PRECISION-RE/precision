use precision_claims::{
    EvidenceAddress, NamespaceEvidence, NativeQualification, ReadCertificate, ReadObservation,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::EvidenceFileError;
use super::constants::{EVIDENCE_BLOCK_ITEMS, INLINE_EVIDENCE_BYTES};
use super::evidence_layout::EvidenceLayout;
use crate::{RecordError, decode_record, encode_record};

/// Reassembles one namespace. Neither counts nor page positions are allocation requests.
pub(super) fn decode_blocks<'a>(
    address: EvidenceAddress,
    number: usize,
    header: &[u8],
    mut blocks: impl Iterator<Item = (usize, &'a [u8])>,
) -> Result<NamespaceEvidence, EvidenceFileError> {
    let at_header = |source| EvidenceFileError::Record {
        address,
        line: number,
        source,
    };
    let layout: EvidenceLayout = decode_record(header).map_err(at_header)?;
    let mut last = number;
    let reads: Vec<ReadObservation> = read_field(address, &mut last, &mut blocks, layout.reads)?;
    // ReadCertificate::new sorts and deduplicates. Never let it repair a malformed stored certificate.
    if !reads.is_sorted_by(|left, right| left < right) {
        return Err(at_header(RecordError::NotCanonical));
    }
    let qualification = NativeQualification {
        mapping: layout.mapping,
        references: read_field(address, &mut last, &mut blocks, layout.references)?,
        return_reads: read_field(address, &mut last, &mut blocks, layout.return_reads)?,
        return_queries: read_field(address, &mut last, &mut blocks, layout.return_queries)?,
        refusals: read_field(address, &mut last, &mut blocks, layout.refusals)?,
    };
    if let Some((index, _)) = blocks.next() {
        return Err(malformed(address, index + 1));
    }
    let record = NamespaceEvidence {
        namespace: layout.namespace,
        reads: ReadCertificate::new(reads),
        qualification,
    };
    if encode_record(&record).map_err(at_header)?.len() <= INLINE_EVIDENCE_BYTES {
        return Err(at_header(RecordError::NotCanonical));
    }
    Ok(record)
}

fn read_field<'a, T: Serialize + DeserializeOwned>(
    address: EvidenceAddress,
    last: &mut usize,
    blocks: &mut impl Iterator<Item = (usize, &'a [u8])>,
    count: usize,
) -> Result<Vec<T>, EvidenceFileError> {
    let mut values = Vec::new();
    while values.len() < count {
        let (index, line) = blocks.next().ok_or_else(|| malformed(address, *last + 1))?;
        *last = index + 1;
        let part: Vec<T> = decode_record(line).map_err(|source| EvidenceFileError::Record {
            address,
            line: *last,
            source,
        })?;
        if part.len() != (count - values.len()).min(EVIDENCE_BLOCK_ITEMS) {
            return Err(malformed(address, *last));
        }
        values.extend(part);
    }
    Ok(values)
}

fn malformed(address: EvidenceAddress, line: usize) -> EvidenceFileError {
    EvidenceFileError::Record {
        address,
        line,
        source: RecordError::NotCanonical,
    }
}
