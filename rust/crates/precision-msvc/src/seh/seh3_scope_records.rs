use super::constants::{SEH_SCOPE_RECORD_BYTES, SEH3_TOPMOST_TRY_LEVEL};
use super::encoded_scope_record::words_of_bytes;
use super::{EnclosingFault, EncodedScopeRecord, Seh3ScopeError, enclosing_parent};

/// Decode the records of an SEH3 scope table from its complete bytes, in the table's own coordinates.
///
/// # Errors
/// [`Seh3ScopeError`] for a table that is not whole records, or a negative level other than the SEH3 terminal.
/// Also a level that does not name an earlier record.
pub fn decode_seh3_scope_records(bytes: &[u8]) -> Result<Vec<EncodedScopeRecord>, Seh3ScopeError> {
    let total = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let (records, remainder) = bytes.as_chunks::<SEH_SCOPE_RECORD_BYTES>();
    if !remainder.is_empty() {
        return Err(Seh3ScopeError::Size { bytes: total });
    }
    records
        .iter()
        .enumerate()
        .map(|(position, record)| {
            let index = u32::try_from(position)
                .map_err(|_| Seh3ScopeError::RecordCount { bytes: total })?;
            decode_record(index, record)
        })
        .collect()
}

/// One record from its three little-endian words: previous level, filter and handler.
fn decode_record(
    index: u32,
    record: &[u8; SEH_SCOPE_RECORD_BYTES],
) -> Result<EncodedScopeRecord, Seh3ScopeError> {
    let words = words_of_bytes(record);
    let level = words[0].cast_signed();
    match enclosing_parent(index, level, SEH3_TOPMOST_TRY_LEVEL) {
        Ok(_) => Ok(EncodedScopeRecord::from_words(index, words)),
        Err(EnclosingFault::Negative(level)) => Err(Seh3ScopeError::WrongTerminal { index, level }),
        Err(EnclosingFault::NotEarlier { enclosing }) => {
            Err(Seh3ScopeError::EnclosingOrder { index, enclosing })
        }
    }
}
