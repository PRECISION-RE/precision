use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::{RecordError, encode_record};

/// Full-record additions union; ancestor records require retention by every actual parent.
pub(super) fn merge_immutable_records<T: Clone + Serialize>(
    base: &[T],
    first: &[T],
    remaining: &[&[T]],
) -> Result<Vec<T>, RecordError> {
    let base: BTreeSet<_> = base.iter().map(encode_record).collect::<Result<_, _>>()?;
    let parents: Vec<_> = std::iter::once(first)
        .chain(remaining.iter().copied())
        .map(by_bytes)
        .collect::<Result<_, _>>()?;
    let mut retained = BTreeMap::new();
    for (bytes, record) in parents.iter().flat_map(|parent| parent.iter()) {
        if !base.contains(bytes) || parents.iter().all(|parent| parent.contains_key(bytes)) {
            retained.entry(bytes).or_insert_with(|| (*record).clone());
        }
    }
    Ok(retained.into_values().collect())
}

fn by_bytes<T: Serialize>(records: &[T]) -> Result<BTreeMap<Vec<u8>, &T>, RecordError> {
    records
        .iter()
        .map(|record| Ok((encode_record(record)?, record)))
        .collect()
}
