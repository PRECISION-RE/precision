use std::collections::{BTreeMap, btree_map::Entry};

use super::{MergeRecord, MergeRecordError, MergeRecordId};

/// Semantic identity order with exact provenance union for repeated records.
pub(crate) fn canonical_records(
    records: impl IntoIterator<Item = MergeRecord>,
) -> Result<Vec<MergeRecord>, MergeRecordError> {
    let mut by_id: BTreeMap<MergeRecordId, MergeRecord> = BTreeMap::new();
    for record in records {
        match by_id.entry(record.identity()?) {
            Entry::Vacant(entry) => {
                entry.insert(record);
            }
            Entry::Occupied(mut entry) => {
                let combined = entry.get().combine_provenance(&record)?;
                entry.insert(combined);
            }
        }
    }
    Ok(by_id.into_values().collect())
}
