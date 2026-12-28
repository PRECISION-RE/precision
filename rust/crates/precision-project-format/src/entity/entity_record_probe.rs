use serde::Deserialize;
use serde_json::value::RawValue;

use crate::RecordError;

#[derive(Deserialize)]
struct EntityRecordProbe<'a> {
    #[serde(borrow)]
    merge: Option<&'a RawValue>,
}

pub(super) fn is_merge_record(bytes: &[u8]) -> Result<bool, RecordError> {
    let probe: EntityRecordProbe<'_> =
        serde_json::from_slice(bytes).map_err(RecordError::Malformed)?;
    Ok(probe.merge.is_some())
}
