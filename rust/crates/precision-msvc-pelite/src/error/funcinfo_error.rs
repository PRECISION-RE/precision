use precision_msvc::MsvcMetadataError;

use super::FuncInfoCount;

/// Exact refusal of a `FuncInfo` table read from its own bytes.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FuncInfoError {
    /// The first word is not a `FuncInfo` compiler signature of a supported generation.
    #[error("FuncInfo table begins with the signature {magic:#x}, which no generation names")]
    Signature {
        /// The unmasked first word of the table.
        magic: u32,
    },
    /// A record or header lies beyond the bytes.
    #[error("FuncInfo record at byte {offset} of {bytes} is beyond the bytes")]
    Truncated {
        /// Byte offset of the record.
        offset: usize,
        /// Byte length of the bytes.
        bytes: usize,
    },
    /// A count that the layout cannot hold as a negative value.
    #[error("FuncInfo count {field:?} is negative: {value}")]
    Count {
        /// The counted field.
        field: FuncInfoCount,
        /// The negative encoded value.
        value: i32,
    },
    /// A table pointer that is absent where the count names records.
    #[error("FuncInfo pointer at byte {offset} is absent where records are counted")]
    Unlinked {
        /// Byte offset of the pointer field.
        offset: usize,
    },
    /// A table pointer that names code outside this table, where the count names records.
    #[error(
        "FuncInfo pointer at byte {offset} names code outside the table where records are counted"
    )]
    RemoteTable {
        /// Byte offset of the pointer field.
        offset: usize,
    },
    /// A state below the terminal or not below the count of its unwind map.
    #[error("FuncInfo state {state} exceeds its map count {count}")]
    StateRange {
        /// The encoded state.
        state: i32,
        /// The number of states of the map.
        count: u32,
    },
    /// An unwind transition that does not reduce the current state.
    #[error("FuncInfo unwind state {state} transitions to {to_state}")]
    UnwindOrder {
        /// The current map index.
        state: u32,
        /// The encoded next state.
        to_state: i32,
    },
    /// A try block whose state interval is not ordered.
    #[error("FuncInfo try interval ({low}, {high}, {catch_high}) is unordered")]
    TryRange {
        /// The inclusive first protected state.
        low: i32,
        /// The inclusive last protected state.
        high: i32,
        /// The highest catch state.
        catch_high: i32,
    },
    /// A record that the table source refused for a reason no `FuncInfo` rule names.
    #[error("FuncInfo record is unreadable from its source")]
    Source(#[source] MsvcMetadataError),
}
