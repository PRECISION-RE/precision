use super::constants::{
    SEH_SCOPE_RECORD_BYTES, SEH_SCOPE_RECORD_WORDS, SEH4_HEADER_BYTES, SEH4_TOPMOST_TRY_LEVEL,
};
use super::encoded_scope_record::words_of_bytes;
use super::{
    EnclosingFault, EncodedScopeRecord, Seh4RecordError, Seh4ScopeError, enclosing_parent,
};

/// Decode one SEH4 scope record from its index and its three encoded words.
///
/// The enclosing level is the index of an earlier record, or the SEH4 terminal `SEH4_TOPMOST_TRY_LEVEL`.
///
/// # Errors
/// [`Seh4RecordError`] for a negative level other than the terminal, or a level that does not name an earlier record.
pub fn decode_seh4_scope_record(
    index: u32,
    words: [u32; SEH_SCOPE_RECORD_WORDS],
) -> Result<EncodedScopeRecord, Seh4RecordError> {
    let record = EncodedScopeRecord::from_words(index, words);
    match enclosing_parent(index, record.enclosing_level, SEH4_TOPMOST_TRY_LEVEL) {
        Ok(_) => Ok(record),
        Err(EnclosingFault::Negative(level)) => {
            Err(Seh4RecordError::WrongTerminal { index, level })
        }
        Err(EnclosingFault::NotEarlier { enclosing }) => {
            Err(Seh4RecordError::EnclosingOrder { index, enclosing })
        }
    }
}

/// Validate an SEH4 scope table from its complete bytes and return its record count.
///
/// The table is a cookie header followed by records, each decoded by [`decode_seh4_scope_record`].
///
/// # Errors
/// [`Seh4ScopeError`] for a table shorter than its header, or a table whose records are not whole.
/// Also a record that [`decode_seh4_scope_record`] refuses.
pub fn seh4_scope_record_count(bytes: &[u8]) -> Result<u32, Seh4ScopeError> {
    let total = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let records = bytes
        .get(SEH4_HEADER_BYTES..)
        .ok_or(Seh4ScopeError::Header { bytes: total })?;
    let (chunks, remainder) = records.as_chunks::<SEH_SCOPE_RECORD_BYTES>();
    if !remainder.is_empty() {
        return Err(Seh4ScopeError::Size { bytes: total });
    }
    let records_count = u64::try_from(chunks.len()).unwrap_or(u64::MAX);
    for (position, record) in chunks.iter().enumerate() {
        let index = u32::try_from(position).map_err(|_| Seh4ScopeError::RecordCount {
            count: records_count,
            bytes: total,
        })?;
        decode_seh4_scope_record(index, words_of_bytes(record)).map_err(
            |refusal| match refusal {
                Seh4RecordError::WrongTerminal { index, level } => {
                    Seh4ScopeError::WrongTerminal { index, level }
                }
                Seh4RecordError::EnclosingOrder { index, enclosing } => {
                    Seh4ScopeError::EnclosingOrder { index, enclosing }
                }
            },
        )?;
    }
    u32::try_from(records_count).map_err(|_| Seh4ScopeError::RecordCount {
        count: records_count,
        bytes: total,
    })
}
