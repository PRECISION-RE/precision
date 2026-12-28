use std::fmt;

use serde::{Deserialize, Serialize};

/// A record of an evidence set: the index of its chunk in the root and its logical index in that chunk.
///
/// Chunks are content-addressed, so a position names the same record for as long as the evidence set does.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[wire(view = EvidencePositionView)]
pub struct EvidencePosition {
    /// Index of the chunk in the root's chunk list.
    pub chunk: usize,
    /// Index of the namespace within the chunk, independent of physical continuation lines.
    pub record: usize,
}

impl EvidencePosition {
    /// The position `text` spells as `chunk:record`, `None` for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (chunk, record) = text.split_once(':')?;
        Some(Self {
            chunk: chunk.parse().ok()?,
            record: record.parse().ok()?,
        })
    }
}

impl fmt::Display for EvidencePosition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.chunk, self.record)
    }
}
