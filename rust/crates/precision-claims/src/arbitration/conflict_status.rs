use serde::{Deserialize, Serialize};

/// Where a conflict stands in its handling by humans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictStatus {
    /// Nobody has looked at it.
    Open,
    /// A human saw it and left it as it is.
    Acknowledged,
    /// A human decision settled it.
    Resolved,
    /// A change of claims replaced it by another conflict or removed it.
    Superseded,
}
