use std::ops::ControlFlow;

use precision_claims::{EvidenceAddress, NamespaceEvidence};
use precision_project_format::{
    EvidenceChunkWindow, EvidenceFileError, EvidenceRoot, decode_evidence_chunk_window,
    decode_evidence_root,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead};

use super::journal::Journal;
use crate::error::JournalError;
use crate::tables::read_evidence;
use crate::{EvidencePage, EvidencePosition};

/// Evidence items with their positions, in stored order.
type EvidenceWindow = Vec<(EvidencePosition, NamespaceEvidence)>;

impl<S: Store> Journal<S> {
    /// Examined namespace evidence stored at `address`, `None` when no entry added its root file.
    ///
    /// A chunk the root lists but the store lacks fails the read of this evidence only.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::EvidenceFile`] for evidence that does not decode.
    pub fn namespace_evidence(
        &self,
        address: EvidenceAddress,
    ) -> Result<Option<Vec<NamespaceEvidence>>, JournalError> {
        let reader = self.store.read()?;
        let Some(root) = read_root(&reader, address, &self.bounds)? else {
            return Ok(None);
        };
        let mut records = Vec::new();
        for &chunk in root.chunks() {
            records.extend(read_chunk(&reader, chunk, &self.bounds, 0, usize::MAX)?.records);
        }
        Ok(Some(records))
    }
}

/// The guard is released before looking up any chunk of this root.
fn read_root(
    reader: &impl StoreRead,
    address: EvidenceAddress,
    bounds: &ResourceBounds,
) -> Result<Option<EvidenceRoot>, JournalError> {
    Ok(read_evidence(reader, address, |bytes| {
        decode_evidence_root(address, bytes, bounds)
    })?
    .transpose()?)
}

/// A named chunk is mandatory. Store failures take precedence over a missing-file diagnosis.
fn read_chunk(
    reader: &impl StoreRead,
    address: EvidenceAddress,
    bounds: &ResourceBounds,
    start: usize,
    limit: usize,
) -> Result<EvidenceChunkWindow, JournalError> {
    let offered = read_evidence(reader, address, |bytes| {
        decode_evidence_chunk_window(address, bytes, bounds, start, limit)
    })?;
    Ok(offered.ok_or(EvidenceFileError::Missing { address })??)
}

impl<S: Store> Journal<S> {
    /// One chunk of the evidence set at `address`, with the index of the chunk after it.
    ///
    /// Current catalogue evidence is a single chunk at index zero until stored.
    /// `None` when the evidence is absent or the set has no chunk at `chunk`.
    /// A nested source stop returns `ControlFlow::Break` without a page.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::EvidenceFile`] for a root or chunk that does not decode,
    /// or a chunk the root lists that the store lacks.
    pub fn namespace_evidence_page(
        &self,
        address: EvidenceAddress,
        chunk: usize,
    ) -> Result<ControlFlow<(), Option<EvidencePage>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let Some(root) = read_root(&reader, address, &self.bounds)? else {
            if chunk != 0 {
                return Ok(ControlFlow::Continue(None));
            }
            // Current evidence is derived: it is held once a review writes it, and served from the catalogue until then.
            let ControlFlow::Continue(snapshot) = self.arbitration_snapshot()? else {
                return Ok(ControlFlow::Break(()));
            };
            return Ok(snapshot.current_evidence(address)?.map_continue(|record| {
                record.map(|record| EvidencePage::new(vec![record], None))
            }));
        };
        let chunks = root.chunks();
        let Some(&chunk_address) = chunks.get(chunk) else {
            return Ok(ControlFlow::Continue(None));
        };
        let records = read_chunk(&reader, chunk_address, &self.bounds, 0, usize::MAX)?.records;
        let next_chunk = (chunk + 1 < chunks.len()).then_some(chunk + 1);
        Ok(ControlFlow::Continue(Some(EvidencePage::new(
            records, next_chunk,
        ))))
    }
}

impl<S: Store> Journal<S> {
    /// Records of the evidence set at `address` after `after`, at most `limit`, each with its position.
    ///
    /// Chunks are read in order from the namespace after `after`. Only the window's namespaces are decoded.
    /// A window ends exactly at `limit` records while the set holds more, so a caller resumes after its last
    /// position. `None` when no entry added the root file and no current evidence stands at `address`.
    /// A nested source stop returns `ControlFlow::Break` without a window.
    ///
    /// # Errors
    ///
    /// The errors of the store and [`JournalError::EvidenceFile`] for a root or chunk that does not decode,
    /// a chunk the root lists that the store lacks, or a record line that is not canonical.
    pub fn namespace_evidence_window(
        &self,
        address: EvidenceAddress,
        after: Option<EvidencePosition>,
        limit: usize,
    ) -> Result<ControlFlow<(), Option<EvidenceWindow>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reader = self.store.read()?;
        let Some(root) = read_root(&reader, address, &self.bounds)? else {
            // Current evidence is derived: it is held once a review writes it, and served from the catalogue until then.
            let ControlFlow::Continue(snapshot) = self.arbitration_snapshot()? else {
                return Ok(ControlFlow::Break(()));
            };
            return Ok(snapshot.current_evidence(address)?.map_continue(|record| {
                record.map(|record| {
                    if after.is_none() && limit != 0 {
                        vec![(EvidencePosition::default(), record)]
                    } else {
                        Vec::new()
                    }
                })
            }));
        };
        let chunks = root.chunks();
        let (mut chunk, mut record) = after.map_or((0, 0), |position| {
            (position.chunk, position.record.saturating_add(1))
        });
        let mut window = Vec::new();
        while window.len() < limit {
            let Some(&chunk_address) = chunks.get(chunk) else {
                break;
            };
            let part = read_chunk(
                &reader,
                chunk_address,
                &self.bounds,
                record,
                limit - window.len(),
            )?;
            let more = part.has_more;
            window.extend(
                part.records
                    .into_iter()
                    .enumerate()
                    .map(|(offset, evidence)| {
                        (
                            EvidencePosition {
                                chunk,
                                record: record + offset,
                            },
                            evidence,
                        )
                    }),
            );
            if more {
                break;
            }
            chunk += 1;
            record = 0;
        }
        Ok(ControlFlow::Continue(Some(window)))
    }
}
