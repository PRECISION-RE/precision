use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::FuncInfoCount;

/// Malformed absolute PE32 C++ exception metadata.
#[derive(Debug, Error, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MsvcExceptionError {
    /// The image machine does not use this absolute PE32 layout.
    #[error("unsupported exception metadata machine {machine:#x}")]
    UnsupportedMachine {
        /// Image file's machine number.
        machine: u16,
    },
    /// `FuncInfo` magic selects no supported absolute PE32 layout.
    #[error("unsupported PE32 exception metadata signature {magic:#x}")]
    Signature {
        /// Encoded magic word including BBT flags.
        magic: u32,
    },
    /// An exception map declares a negative entry count.
    #[error("negative exception count {count} of {field:?} at {address:?}")]
    NegativeCount {
        /// Address of the owning descriptor.
        address: VirtualAddress,
        /// The counted field whose value is negative.
        field: FuncInfoCount,
        /// Encoded signed count.
        count: i32,
    },
    /// An exception state is outside its containing unwind map.
    #[error("exception state {state} at {address:?} exceeds map count {count}")]
    StateRange {
        /// Address of the owning descriptor.
        address: VirtualAddress,
        /// Encoded state.
        state: i32,
        /// Number of states in the containing map.
        count: u32,
    },
    /// An unwind transition does not reduce the current state.
    #[error("unwind state {state} at {address:?} transitions to {to_state}")]
    UnwindOrder {
        /// Address of the unwind entry.
        address: VirtualAddress,
        /// Current map index.
        state: u32,
        /// Encoded next state.
        to_state: i32,
    },
    /// A try/catch state interval is not ordered.
    #[error("unordered try interval ({low}, {high}, {catch_high}) at {address:?}")]
    TryRange {
        /// Address of the try descriptor.
        address: VirtualAddress,
        /// Inclusive first protected state.
        low: i32,
        /// Inclusive last protected state.
        high: i32,
        /// Highest catch state.
        catch_high: i32,
    },
    /// A table pointer names no table where its records are counted.
    #[error("table pointer at {address:?} names no table where records are counted")]
    UnlinkedTable {
        /// Address of the pointer field.
        address: VirtualAddress,
    },
}
