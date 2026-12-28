use super::{DerivedDiscard, StoreSchemaVersion};

/// Outcome of the store schema check at open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreSchemaAdmission {
    /// The store had no schema marker and received the supported version.
    Created,
    /// The stored version equals the supported version.
    Current,
    /// A store carrying its layout control at the predecessor version was re-stamped to the family layout; its rows
    /// and its initialized control are kept.
    Restamped {
        /// Version the store held before the re-stamp.
        from: StoreSchemaVersion,
        /// Version the store holds after the re-stamp.
        to: StoreSchemaVersion,
    },
    /// An older store was upgraded; its derived rows were discarded and are recomputed.
    Upgraded {
        /// Version the store held before the upgrade.
        from: StoreSchemaVersion,
        /// Derived rows removed by the upgrade.
        discarded: DerivedDiscard,
    },
}
