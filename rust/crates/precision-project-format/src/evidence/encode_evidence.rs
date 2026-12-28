use precision_claims::{EvidenceAddress, NamespaceEvidence};
use precision_resource_bounds::ResourceBounds;

use super::constants::{EVIDENCE_BLOCK_ITEMS, INLINE_EVIDENCE_BYTES};
use super::evidence_layout::EvidenceLayout;
use super::{EncodedEvidence, EvidenceFileError, EvidenceRoot, StoredEvidence};
use crate::RecordFileError;
use crate::codec::{RecordFileWriter, encode_records};
use crate::constants::EVIDENCE_RECORDS_PER_CHUNK;

/// Writes evidence as chunk files of the fixed record count and one root that lists them in order.
///
/// Admission counts each physical line, including the continuations of a large namespace.
///
/// # Errors
///
/// [`EvidenceFileError::Write`] when a chunk exceeds a configured bound.
pub fn encode_evidence(
    records: &[NamespaceEvidence],
    bounds: &ResourceBounds,
) -> Result<EncodedEvidence, EvidenceFileError> {
    encode_chunks(records, Some(bounds))
}

/// Encodes evidence without the configured write bounds.
///
/// The chunk layout and the root address depend on the content alone, so this encoding names the same
/// root as [`encode_evidence`] under any configuration.
///
/// # Errors
///
/// [`EvidenceFileError::Write`] when a record cannot be encoded.
pub fn encode_evidence_unbounded(
    records: &[NamespaceEvidence],
) -> Result<EncodedEvidence, EvidenceFileError> {
    encode_chunks(records, None)
}

/// Verifies a namespace against the address of either admitted layout, then returns its current files.
/// The earlier inline form is used only for comparison. Every new file uses the bounded layout when writing.
///
/// # Errors
/// [`EvidenceFileError::Write`] on encoding failure or a write outside the supplied limits.
pub fn encode_verified_evidence(
    record: &NamespaceEvidence,
    address: EvidenceAddress,
    bounds: Option<&ResourceBounds>,
) -> Result<Option<EncodedEvidence>, EvidenceFileError> {
    let records = std::slice::from_ref(record);
    let current = encode_chunks(records, bounds)?;
    if current.root().address() != address {
        let inline = encode_records(records, None).map_err(EvidenceFileError::Write)?;
        let legacy = root_file(vec![StoredEvidence::address_of(&inline)], None)
            .map_err(EvidenceFileError::Write)?;
        if legacy.address() != address {
            return Ok(None);
        }
    }
    Ok(Some(current))
}

fn encode_chunks(
    records: &[NamespaceEvidence],
    bounds: Option<&ResourceBounds>,
) -> Result<EncodedEvidence, EvidenceFileError> {
    let chunks = records
        .chunks(EVIDENCE_RECORDS_PER_CHUNK)
        .map(|group| encode_chunk(group, bounds))
        .collect::<Result<Vec<_>, _>>()
        .map_err(EvidenceFileError::Write)?;
    let root = root_file(chunks.iter().map(StoredEvidence::address).collect(), bounds)
        .map_err(EvidenceFileError::Write)?;
    Ok(EncodedEvidence::new(root, chunks))
}

fn root_file(
    chunks: Vec<EvidenceAddress>,
    bounds: Option<&ResourceBounds>,
) -> Result<StoredEvidence, RecordFileError> {
    encode_records(&[EvidenceRoot::new(chunks)], bounds).map(StoredEvidence::of_bytes)
}

fn encode_chunk(
    group: &[NamespaceEvidence],
    bounds: Option<&ResourceBounds>,
) -> Result<StoredEvidence, RecordFileError> {
    let mut writer = RecordFileWriter::new(bounds, group.len())?;
    for record in group {
        let inline = writer.encode(record)?;
        if inline.len() <= INLINE_EVIDENCE_BYTES {
            writer.push_encoded(&inline)?;
            continue;
        }
        drop(inline);
        writer.push(&EvidenceLayout::from(record))?;
        let qualification = &record.qualification;
        write_blocks(&mut writer, record.reads.observations())?;
        write_blocks(&mut writer, &qualification.references)?;
        write_blocks(&mut writer, &qualification.return_reads)?;
        write_blocks(&mut writer, &qualification.return_queries)?;
        write_blocks(&mut writer, &qualification.refusals)?;
    }
    Ok(StoredEvidence::of_bytes(writer.finish()))
}

fn write_blocks<T: serde::Serialize>(
    writer: &mut RecordFileWriter<'_>,
    values: &[T],
) -> Result<(), RecordFileError> {
    for block in values.chunks(EVIDENCE_BLOCK_ITEMS) {
        writer.push(&block)?;
    }
    Ok(())
}
