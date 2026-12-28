use std::fmt;

use precision_resource_bounds::ResourceBound;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// The per-namespace bound a retained namespace exceeds, named in the cause that holds it out of current support.
///
/// Only the name is stored: the limit and the measure are derived from the header and the bounds in force when the
/// cause is read, so reopening with another limit never rewrites the cause of a namespace the new limit still holds.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = RetentionLimitView)]
#[wire_source(error = RetentionLimitSourceError, constructed, buffered_error = RetentionLimitBufferedSourceError)]
pub enum RetentionLimit {
    /// The claims and read observations the namespace retains outnumber the entry-count bound.
    EntryCount,
    /// The rows the namespace retains outweigh the pass-memory bound.
    PassMemory,
}

impl RetentionLimit {
    /// The resource bound this limit names.
    #[must_use]
    pub const fn bound(self) -> ResourceBound {
        match self {
            Self::EntryCount => ResourceBound::EntryCount,
            Self::PassMemory => ResourceBound::PassMemory,
        }
    }

    /// Snake-case name of the limit, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::EntryCount => "entry_count",
            Self::PassMemory => "pass_memory",
        }
    }
}

impl fmt::Display for RetentionLimit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
