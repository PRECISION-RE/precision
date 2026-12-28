use std::ops::{Bound, ControlFlow};

use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::access::{decode, journal_sequence};
use crate::{JournalEntry, JournalError, Sequence};

/// Admit each entry while its row guard is live. Only the consumer's retained state crosses rows.
pub(crate) fn visit_entries(
    reader: &impl precision_store::StoreRead,
    bounds: &ResourceBounds,
    first: Sequence,
    retained: u64,
    mut visit: impl FnMut(&JournalEntry) -> Result<u64, JournalError>,
) -> Result<Sequence, JournalError> {
    visit_entry_bytes(reader, bounds, first, retained, |sequence, bytes| {
        let entry = decode_entry(sequence, bytes, bounds)?;
        visit(&entry).map(ControlFlow::Continue)
    })
}

/// Walk a contiguous range in key order. NONE starts before the first possible key, including malformed ones.
/// The consumer reports the bytes it still owns before the next diagnostic can be retained.
pub(crate) fn visit_entry_bytes(
    reader: &impl precision_store::StoreRead,
    bounds: &ResourceBounds,
    first: Sequence,
    mut retained: u64,
    mut visit: impl FnMut(Sequence, &[u8]) -> Result<ControlFlow<(), u64>, JournalError>,
) -> Result<Sequence, JournalError> {
    let mut last = Sequence::new(first.get().saturating_sub(1));
    let first_key = first.key();
    let start = if first == Sequence::NONE {
        Bound::Unbounded
    } else {
        Bound::Included(first_key.as_slice())
    };
    let mut inspect = |key: &[u8], bytes: &[u8]| {
        let sequence = journal_sequence(key, bounds, retained)?;
        let expected = last.next().ok_or(JournalError::SequenceExhausted)?;
        if sequence != expected {
            return Err(JournalError::RetainedSequenceGap {
                expected,
                actual: sequence,
            });
        }
        last = sequence;
        match visit(sequence, bytes)? {
            ControlFlow::Continue(held) => {
                retained = held;
                Ok(ControlFlow::Continue(()))
            }
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    };
    let mut failure = None;
    reader.visit_range(
        crate::constants::JOURNAL_TABLE,
        start,
        Bound::Unbounded,
        &mut |key, bytes| match inspect(key, bytes) {
            Ok(flow) => flow,
            Err(source) => {
                failure = Some(source);
                ControlFlow::Break(())
            }
        },
    )?;
    failure.map_or(Ok(last), Err)
}

/// Intrinsic canonical decoding followed by complete configured retained-claim admission.
pub(crate) fn decode_entry(
    sequence: Sequence,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<JournalEntry, JournalError> {
    bounds.check(ResourceBound::PassMemory, bytes.len() as u64)?;
    let entry: JournalEntry = decode("journal", bytes)?;
    if sequence != entry.sequence() {
        return Err(JournalError::RetainedSequenceMismatch {
            table: "journal",
            key: sequence,
            recorded: entry.sequence(),
        });
    }
    admit_entry(&entry, bounds)?;
    Ok(entry)
}

/// Complete dependencies from entity and review pre/postimages before publication or copying.
pub(crate) fn admit_entry(
    entry: &JournalEntry,
    bounds: &ResourceBounds,
) -> Result<(), JournalError> {
    for claim in entry
        .changes()
        .iter()
        .flat_map(crate::EntityChange::claim_evidence)
        .chain(
            entry
                .conflicts()
                .iter()
                .flat_map(crate::ConflictChange::claim_evidence),
        )
    {
        claim
            .content()
            .admit_dependencies(bounds)
            .map_err(|source| JournalError::ClaimAdmission {
                claim: claim.id(),
                source: Box::<precision_claims::ClaimError>::new(source.into()).into(),
            })?;
    }
    for change in entry.changes() {
        change.before_file()?.to_bytes_bounded(bounds)?;
        change.after_file()?.to_bytes_bounded(bounds)?;
    }
    for change in entry.conflicts() {
        change.before_file()?.to_bytes_bounded(bounds)?;
        change.after_file()?.to_bytes_bounded(bounds)?;
    }
    for change in entry.merge_reviews() {
        change.before_file()?.to_bytes_bounded(bounds)?;
        change.after_file()?.to_bytes_bounded(bounds)?;
    }
    for change in entry.evidence() {
        super::evidence::verify_evidence(change.address(), change.bytes(), bounds)?;
    }
    if let Some(change) = entry.manifest() {
        change.before().to_bytes_bounded(bounds)?;
        change.after().to_bytes_bounded(bounds)?;
    }
    Ok(())
}
