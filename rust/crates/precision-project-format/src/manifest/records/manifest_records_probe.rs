use precision_resource_bounds::ResourceBounds;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{ManifestMergeRecords, ManifestMergeRecordsError};
use crate::{ManifestError, MergeRecord, RecordError};

#[derive(Deserialize)]
struct ManifestRecordsProbe<'a> {
    #[serde(default, borrow)]
    merge_records: Vec<&'a RawValue>,
}

pub(crate) fn admit_manifest_records(
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<(), ManifestError> {
    let probe: ManifestRecordsProbe<'_> = serde_json::from_slice(bytes)
        .map_err(|source| ManifestError::Record(RecordError::Malformed(source)))?;
    ManifestMergeRecords::admit_count(probe.merge_records.len(), bounds)?;
    for record in probe.merge_records {
        MergeRecord::admit_size(record.get().as_bytes(), bounds)
            .map_err(ManifestMergeRecordsError::from)?;
    }
    Ok(())
}
