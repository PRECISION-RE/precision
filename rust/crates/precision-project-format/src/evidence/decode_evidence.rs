use precision_claims::{EvidenceAddress, NamespaceEvidence};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::decode_blocks::decode_blocks;
use super::{EvidenceChunkWindow, EvidenceFileError, EvidenceRoot, StoredEvidence};
use crate::codec::decode_record;
use crate::constants::LINE_FEED;

/// Decodes the root of one evidence set after its digest is verified, listing its chunks in order.
///
/// # Errors
///
/// [`EvidenceFileError::Digest`] for bytes that do not hash to their address,
/// [`EvidenceFileError::Read`] above the pass-memory bound, and [`EvidenceFileError::Record`] for a non-canonical root.
pub fn decode_evidence_root(
    address: EvidenceAddress,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<EvidenceRoot, EvidenceFileError> {
    verify(address, bytes, bounds)?;
    decode_single(address, bytes)
}

/// Reads one evidence set from its root bytes, fetching each chunk by its address on use.
///
/// The root is checked against its address first, and each fetched chunk against the address the root lists for it.
/// Reads apply the digest and the pass-memory bound only, so a record bound lowered after admission never makes
/// admitted evidence unreadable.
///
/// # Errors
///
/// [`EvidenceFileError::Digest`] for bytes that do not hash to their address,
/// [`EvidenceFileError::Missing`] for an address the fetch cannot supply,
/// [`EvidenceFileError::Read`] for bytes above the pass-memory bound, and
/// [`EvidenceFileError::Record`] for a line that is not a canonical record.
pub fn decode_evidence(
    root_address: EvidenceAddress,
    root_bytes: &[u8],
    bounds: &ResourceBounds,
    mut fetch: impl FnMut(EvidenceAddress) -> Option<Vec<u8>>,
) -> Result<Vec<NamespaceEvidence>, EvidenceFileError> {
    verify(root_address, root_bytes, bounds)?;
    let root: EvidenceRoot = decode_single(root_address, root_bytes)?;
    let mut records = Vec::new();
    for &chunk in root.chunks() {
        let bytes = fetch(chunk).ok_or(EvidenceFileError::Missing { address: chunk })?;
        records.extend(decode_evidence_chunk(chunk, &bytes, bounds)?);
    }
    Ok(records)
}

/// Reads one chunk file under the address that names it; a refused chunk refuses only itself.
///
/// # Errors
///
/// [`EvidenceFileError::Digest`], [`EvidenceFileError::Read`] or [`EvidenceFileError::Record`], as for
/// [`decode_evidence`].
pub fn decode_evidence_chunk(
    address: EvidenceAddress,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<Vec<NamespaceEvidence>, EvidenceFileError> {
    Ok(decode_evidence_chunk_window(address, bytes, bounds, 0, usize::MAX)?.records)
}

/// Verifies the whole chunk, then decodes at most `limit` namespaces from logical position `start`.
/// A namespace and its array continuations occupy one position. Other positions are skipped without decoding.
///
/// # Errors
///
/// [`EvidenceFileError::Digest`], [`EvidenceFileError::Read`] or [`EvidenceFileError::Record`], as for
/// [`decode_evidence_chunk`]; a record failure names the one line that failed.
pub fn decode_evidence_chunk_window(
    address: EvidenceAddress,
    bytes: &[u8],
    bounds: &ResourceBounds,
    start: usize,
    limit: usize,
) -> Result<EvidenceChunkWindow, EvidenceFileError> {
    verify(address, bytes, bounds)?;
    let body = bytes
        .strip_suffix(&[LINE_FEED])
        .ok_or(EvidenceFileError::Record {
            address,
            line: 0,
            source: crate::RecordError::NotCanonical,
        })?;
    let mut lines = body.split(|byte| *byte == LINE_FEED).enumerate().peekable();
    let mut records = Vec::new();
    let mut skip = start;
    while skip > 0 || records.len() < limit {
        let Some((index, line)) = lines.next() else {
            break;
        };
        // Both inline namespaces and split headers are objects. Only continuations are arrays.
        let mut blocks =
            std::iter::from_fn(|| lines.next_if(|(_, next)| next.first() == Some(&b'[')))
                .peekable();
        if skip > 0 {
            blocks.for_each(drop);
            skip -= 1;
            continue;
        }
        let number = index + 1;
        let record = if blocks.peek().is_some() {
            decode_blocks(address, number, line, blocks)?
        } else {
            decode_record(line).map_err(|source| EvidenceFileError::Record {
                address,
                line: number,
                source,
            })?
        };
        records.push(record);
    }
    let has_more = lines.peek().is_some();
    Ok(EvidenceChunkWindow { records, has_more })
}

fn verify(
    address: EvidenceAddress,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<(), EvidenceFileError> {
    bounds
        .check(
            ResourceBound::PassMemory,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        )
        .map_err(|source| EvidenceFileError::Read { address, source })?;
    if StoredEvidence::address_of(bytes) == address {
        Ok(())
    } else {
        Err(EvidenceFileError::Digest { address })
    }
}

fn decode_single<T: Serialize + DeserializeOwned>(
    address: EvidenceAddress,
    bytes: &[u8],
) -> Result<T, EvidenceFileError> {
    let mut records: Vec<T> = decode_lines(address, bytes)?;
    match records.pop() {
        Some(record) if records.is_empty() => Ok(record),
        _ => Err(EvidenceFileError::Record {
            address,
            line: 1,
            source: crate::RecordError::NotCanonical,
        }),
    }
}

fn decode_lines<T: Serialize + DeserializeOwned>(
    address: EvidenceAddress,
    bytes: &[u8],
) -> Result<Vec<T>, EvidenceFileError> {
    let body = bytes
        .strip_suffix(&[LINE_FEED])
        .ok_or(EvidenceFileError::Record {
            address,
            line: 0,
            source: crate::RecordError::NotCanonical,
        })?;
    body.split(|byte| *byte == LINE_FEED)
        .enumerate()
        .map(|(index, line)| {
            decode_record(line).map_err(|source| EvidenceFileError::Record {
                address,
                line: index + 1,
                source,
            })
        })
        .collect()
}
