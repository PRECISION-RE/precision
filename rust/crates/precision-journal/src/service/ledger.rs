use precision_store::{Store, StoreRead, StoreWriter};

use super::journal::Journal;
use crate::checkpoint::{CheckpointPlan, CheckpointRecord, CheckpointState, JournalRange};
use crate::constants::{
    CHECKPOINTED_KEY, CHECKPOINTS_TABLE, MATERIALIZED_KEY, MAX_ENTRIES_PER_READ,
};
use crate::error::JournalError;
use crate::numbering::Sequence;
use crate::revision::RevisionName;
use crate::tables::{
    copy_index_bytes, decode, inspect_value, read_watermark, visit_records, write_watermark,
};
use precision_project_format::encode_record;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use std::ops::ControlFlow;

impl<S: Store> Journal<S> {
    /// The entries the next checkpoint covers: from the first entry no checkpoint covers, up to the last that
    /// carries the same attribution, so that a checkpoint never mixes two attribution tuples.
    ///
    /// # Errors
    ///
    /// [`JournalError::NotMaterialized`] when the first entry to cover is not in the tree yet, and the errors of
    /// the store.
    pub fn plan_checkpoint(&self) -> Result<Option<CheckpointPlan>, JournalError> {
        let reader = self.store.read()?;
        let checkpointed = read_watermark(&reader, CHECKPOINTED_KEY, &self.bounds)?;
        let materialized = read_watermark(&reader, MATERIALIZED_KEY, &self.bounds)?;
        let last = crate::tables::last_sequence(&reader, &self.bounds)?;
        let Some(first) = checkpointed.next().filter(|first| *first <= last) else {
            return Ok(None);
        };
        if first > materialized {
            return Err(JournalError::NotMaterialized { sequence: first });
        }
        // A page boundary must not split an attribution run. Keep only the first attribution and the range.
        let mut attribution = None;
        let mut last_covered = first;
        let mut count = 0;
        crate::tables::visit_entry_bytes(&reader, &self.bounds, first, 0, |sequence, bytes| {
            let entry = crate::tables::decode_entry(sequence, bytes, &self.bounds)?;
            let author = attribution.get_or_insert_with(|| entry.attribution().clone());
            if entry.attribution() != author {
                return Ok(ControlFlow::Break(()));
            }
            last_covered = sequence;
            count += 1;
            Ok(
                if sequence == materialized || count == MAX_ENTRIES_PER_READ {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(0)
                },
            )
        })?;
        let Some(attribution) = attribution else {
            return Ok(None);
        };
        Ok(Some(CheckpointPlan::new(
            JournalRange::builder()
                .first(first)
                .last(last_covered)
                .build(),
            attribution,
        )))
    }

    /// Records the intent of the checkpoint `plan` durably, before any object of the commit is written.
    ///
    /// `parent` is the revision the commit is built on top of.
    ///
    /// # Errors
    ///
    /// [`JournalError::CheckpointInProgress`] when another checkpoint has an intent and no commit, and the errors
    /// of the store.
    pub fn begin_checkpoint(
        &self,
        plan: &CheckpointPlan,
        parent: Option<RevisionName>,
    ) -> Result<CheckpointRecord, JournalError> {
        let _turn = Self::lock(&self.sequencer);
        let mut writer = self.store.write()?;
        let last = self.last_checkpoint(&writer)?;
        if let Some(open) = &last
            && open.state() == CheckpointState::Intent
        {
            return Err(JournalError::CheckpointInProgress {
                number: open.number(),
            });
        }
        let number = last
            .as_ref()
            .map_or(Sequence::NONE, CheckpointRecord::number)
            .next()
            .ok_or(JournalError::SequenceExhausted)?;
        let record = CheckpointRecord::builder()
            .number(number)
            .state(CheckpointState::Intent)
            .range(plan.range())
            .attribution(plan.attribution().clone())
            .maybe_parent(parent)
            .build();
        self.put_checkpoint(&mut writer, &record)?;
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        Ok(record)
    }

    /// Records that the checkpoint `number` produced `commit`, which is written, flushed, validated and
    /// referenced durably, and marks the entries it covers as checkpointed.
    ///
    /// # Errors
    ///
    /// [`JournalError::NoCheckpointPending`] when the checkpoint has no intent waiting for its commit, and the
    /// errors of the store.
    pub fn record_checkpoint(
        &self,
        number: Sequence,
        commit: RevisionName,
    ) -> Result<CheckpointRecord, JournalError> {
        let _turn = Self::lock(&self.sequencer);
        let mut writer = self.store.write()?;
        let record = self
            .read_checkpoint(&writer, number)?
            .filter(|record| record.state() == CheckpointState::Intent)
            .ok_or(JournalError::NoCheckpointPending { number })?;
        let recorded = record.recorded(commit);
        self.put_checkpoint(&mut writer, &recorded)?;
        write_watermark(&mut writer, CHECKPOINTED_KEY, recorded.range().last())?;
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        Ok(recorded)
    }

    /// Drops the intent of the checkpoint `number`, when recovery finds that its commit never came to exist.
    ///
    /// # Errors
    ///
    /// [`JournalError::NoCheckpointPending`] when the checkpoint has no intent waiting for its commit, and the
    /// errors of the store.
    pub fn abandon_checkpoint(&self, number: Sequence) -> Result<(), JournalError> {
        let _turn = Self::lock(&self.sequencer);
        let mut writer = self.store.write()?;
        self.read_checkpoint(&writer, number)?
            .filter(|record| record.state() == CheckpointState::Intent)
            .ok_or(JournalError::NoCheckpointPending { number })?;
        writer.delete(CHECKPOINTS_TABLE, &number.key())?;
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })
    }

    /// The checkpoint that has an intent and no commit yet, if any.
    ///
    /// # Errors
    ///
    /// The errors of the store.
    pub fn pending_checkpoint(&self) -> Result<Option<CheckpointRecord>, JournalError> {
        Ok(self
            .last_checkpoint(&self.store.read()?)?
            .filter(|record| record.state() == CheckpointState::Intent))
    }

    /// The last checkpoint recorded with its commit, if any.
    ///
    /// # Errors
    ///
    /// The errors of the store.
    pub fn last_recorded_checkpoint(&self) -> Result<Option<CheckpointRecord>, JournalError> {
        let reader = self.store.read()?;
        let mut last = None;
        visit_records(&reader, CHECKPOINTS_TABLE, |key, bytes| {
            let record = decode_checkpoint(key, bytes, &self.bounds)?;
            if record.state() == CheckpointState::Recorded {
                last = Some(record);
            }
            Ok(())
        })?;
        Ok(last)
    }

    fn last_checkpoint(
        &self,
        reader: &impl StoreRead,
    ) -> Result<Option<CheckpointRecord>, JournalError> {
        let mut last = None;
        reader.visit_last(CHECKPOINTS_TABLE, &mut |key, bytes| {
            last = Some(decode_checkpoint(key, bytes, &self.bounds));
            ControlFlow::Break(())
        })?;
        last.transpose()
    }

    fn read_checkpoint(
        &self,
        reader: &impl StoreRead,
        number: Sequence,
    ) -> Result<Option<CheckpointRecord>, JournalError> {
        let key = number.key();
        inspect_value(reader, CHECKPOINTS_TABLE, &key, |bytes| {
            decode_checkpoint(&key, bytes, &self.bounds)
        })?
        .transpose()
    }

    fn put_checkpoint(
        &self,
        writer: &mut impl StoreWriter,
        record: &CheckpointRecord,
    ) -> Result<(), JournalError> {
        let bytes = encode_record(record).map_err(|source| JournalError::CorruptRecord {
            table: "checkpoints",
            source,
        })?;
        self.bounds
            .check(ResourceBound::PassMemory, bytes.len() as u64)?;
        writer.put(CHECKPOINTS_TABLE, &record.number().key(), &bytes)?;
        Ok(())
    }
}

/// Recovery, migration and normal saves must agree on the key and its record.
pub(super) fn decode_checkpoint(
    key: &[u8],
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<CheckpointRecord, JournalError> {
    let Some(sequence) = Sequence::from_key(key) else {
        return Err(JournalError::CheckpointKeyEncoding {
            key: copy_index_bytes(key, bounds, 0)?,
        });
    };
    bounds.check(ResourceBound::PassMemory, bytes.len() as u64)?;
    let record: CheckpointRecord = decode("checkpoints", bytes)?;
    if sequence != record.number() {
        return Err(JournalError::RetainedSequenceMismatch {
            table: "checkpoints",
            key: sequence,
            recorded: record.number(),
        });
    }
    Ok(record)
}
