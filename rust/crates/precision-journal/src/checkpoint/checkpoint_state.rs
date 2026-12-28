use serde::{Deserialize, Serialize};

/// How far a checkpoint has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointState {
    /// The intent is durable; the commit may or may not exist.
    Intent,
    /// The commit is written, flushed, validated and its ref moved and flushed.
    Recorded,
}
