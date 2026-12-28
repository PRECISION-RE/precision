use precision_binary_model::{ByteCount, StageAddress, StageRange};
use thiserror::Error;

/// Invalid table coverage, entry size or image-stage association.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SwitchLayoutError {
    /// No entry bytes belong to the asserted table.
    #[error("switch table storage at {start:?} is empty")]
    EmptyStorage {
        /// Start of the empty storage range.
        start: StageAddress,
    },
    /// A stored table entry has no width.
    #[error("switch table entry size is zero")]
    ZeroEntrySize,
    /// Storage ends inside a table entry.
    #[error("switch table range {storage:?} is not a multiple of {entry_size:?} bytes")]
    PartialEntry {
        /// Storage range containing an incomplete final entry.
        storage: StageRange,
        /// Required byte width of each entry.
        entry_size: ByteCount,
    },
    /// A relative entry's base belongs to another image stage.
    #[error(
        "relative switch base {base:?} and storage {storage:?} belong to different image stages"
    )]
    BaseStageMismatch {
        /// Relative-address base.
        base: StageAddress,
        /// Table storage range.
        storage: StageRange,
    },
    /// The dispatch instruction belongs to another stage than the table.
    #[error(
        "switch dispatch {dispatch:?} and storage {storage:?} belong to different image stages"
    )]
    DispatchStageMismatch {
        /// Indirect branch selecting an entry.
        dispatch: StageAddress,
        /// Table storage range.
        storage: StageRange,
    },
}
