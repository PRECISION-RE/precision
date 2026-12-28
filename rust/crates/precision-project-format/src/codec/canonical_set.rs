use std::collections::BTreeMap;

use serde::Serialize;

use crate::{RecordError, encode_record};

pub(crate) fn canonical_set<T: Serialize>(
    values: impl IntoIterator<Item = T>,
) -> Result<Vec<T>, RecordError> {
    let mut items = BTreeMap::new();
    for value in values {
        items.entry(encode_record(&value)?).or_insert(value);
    }
    Ok(items.into_values().collect())
}
