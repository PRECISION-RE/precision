use precision_project_format::{ConflictFile, EntityFile, FormatVersion, ProjectManifest};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{Store, StoreRead, TableName};

use super::journal::Journal;
use super::ledger::decode_checkpoint;
use crate::JournalError;
use crate::checkpoint::CheckpointState;
use crate::constants::{
    CHECKPOINTED_KEY, CHECKPOINTS_TABLE, CONFLICTS_TABLE, ENTITIES_TABLE, MANIFEST_KEY,
    MANIFEST_TABLE, MATERIALIZED_KEY, MERGE_REVIEWS_TABLE,
};
use crate::numbering::Sequence;
use crate::tables::{
    conflict_from_key, copy_index_bytes, element_from_key, inspect_value, merge_review_from_key,
    parse_merge_review_file, read_watermark, visit_entries, visit_records,
};

impl<S: Store> Journal<S> {
    pub(super) fn validate_retained_state(
        reader: &impl StoreRead,
        bounds: &ResourceBounds,
        supported: &FormatVersion,
    ) -> Result<(), JournalError> {
        for_each_record(
            reader,
            ENTITIES_TABLE,
            ResourceBound::ProjectFileSize,
            bounds,
            |key, bytes| {
                let Some(element) = element_from_key(key) else {
                    return Err(JournalError::EntityKeyEncoding {
                        key: copy_index_bytes(key, bounds, 0)?,
                    });
                };
                EntityFile::parse(element, bytes, bounds).map_err(|source| {
                    JournalError::CorruptIndex {
                        element,
                        source: Box::new(source).into(),
                    }
                })?;
                Ok(())
            },
        )?;
        for_each_record(
            reader,
            CONFLICTS_TABLE,
            ResourceBound::ProjectFileSize,
            bounds,
            |key, bytes| {
                let conflict = conflict_from_key(key)?;
                ConflictFile::parse(conflict, bytes, bounds).map_err(|source| {
                    JournalError::CorruptConflictIndex {
                        conflict,
                        source: Box::new(source).into(),
                    }
                })?;
                Ok(())
            },
        )?;
        for_each_record(
            reader,
            MERGE_REVIEWS_TABLE,
            ResourceBound::ProjectFileSize,
            bounds,
            |key, bytes| {
                parse_merge_review_file(merge_review_from_key(key)?, bytes, bounds)?;
                Ok(())
            },
        )?;
        inspect_value(reader, MANIFEST_TABLE, MANIFEST_KEY, |bytes| {
            ProjectManifest::parse_for_version(bytes, bounds, supported)
                .map_err(|source| JournalError::CorruptManifestIndex { source })
        })?
        .transpose()?;
        let last = validate_history(reader, bounds, supported)?;
        let materialized = validate_watermark(reader, MATERIALIZED_KEY, last, bounds)?;
        validate_watermark(reader, CHECKPOINTED_KEY, materialized, bounds)?;
        visit_records(reader, CHECKPOINTS_TABLE, |key, bytes| {
            let record = decode_checkpoint(key, bytes, bounds)?;
            let sequence = record.number();
            let range = record.range();
            if range.first() == Sequence::NONE
                || range.first() > range.last()
                || range.last() > materialized
            {
                return Err(JournalError::CheckpointRange {
                    number: sequence,
                    range,
                    materialized,
                });
            }
            if (record.state() == CheckpointState::Recorded) != record.commit().is_some() {
                return Err(JournalError::CheckpointCommitState {
                    number: sequence,
                    state: record.state(),
                });
            }
            Ok(())
        })?;
        Ok(())
    }
}

fn validate_history(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    supported: &FormatVersion,
) -> Result<Sequence, JournalError> {
    visit_entries(reader, bounds, Sequence::NONE, 0, |entry| {
        if let Some(change) = entry.manifest() {
            validate_manifest(change.before(), bounds, supported)?;
            validate_manifest(change.after(), bounds, supported)?;
        }
        Ok(0)
    })
}

fn validate_watermark(
    reader: &impl StoreRead,
    key: &[u8],
    through: Sequence,
    bounds: &ResourceBounds,
) -> Result<Sequence, JournalError> {
    let watermark = read_watermark(reader, key, bounds)?;
    if watermark > through {
        return Err(JournalError::WatermarkBeyondHistory {
            key: copy_index_bytes(key, bounds, 0)?,
            watermark,
            through,
        });
    }
    Ok(watermark)
}

fn validate_manifest(
    manifest: &ProjectManifest,
    bounds: &ResourceBounds,
    supported: &FormatVersion,
) -> Result<(), JournalError> {
    let bytes = manifest.to_bytes_bounded(bounds)?;
    ProjectManifest::parse_for_version(&bytes, bounds, supported)?;
    Ok(())
}

fn for_each_record(
    reader: &impl StoreRead,
    table: TableName<'_>,
    size_bound: ResourceBound,
    bounds: &ResourceBounds,
    mut validate: impl FnMut(&[u8], &[u8]) -> Result<(), JournalError>,
) -> Result<(), JournalError> {
    visit_records(reader, table, |key, bytes| {
        bounds.check(size_bound, bytes.len() as u64)?;
        validate(key, bytes)
    })
}
