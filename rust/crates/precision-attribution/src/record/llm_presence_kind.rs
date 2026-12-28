use std::fmt;

use serde::{Deserialize, Serialize};

/// Whether an LLM took part in a change, without the detail of its participation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmPresenceKind {
    /// No LLM took part.
    Absent,
    /// An LLM took part.
    Present,
}

impl LlmPresenceKind {
    /// Presence classification of an optional LLM participation record.
    #[must_use]
    pub const fn from_participation(present: bool) -> Self {
        if present { Self::Present } else { Self::Absent }
    }

    /// Snake-case name of the kind, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Present => "present",
        }
    }
}

impl fmt::Display for LlmPresenceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::LlmPresenceKind;

    #[test]
    fn the_name_of_each_kind_matches_its_serialised_form() {
        for kind in [LlmPresenceKind::Absent, LlmPresenceKind::Present] {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.name()));
        }
    }

    #[test]
    fn participation_presence_has_the_same_semantic_classification() {
        assert_eq!(
            LlmPresenceKind::from_participation(false),
            LlmPresenceKind::Absent
        );
        assert_eq!(
            LlmPresenceKind::from_participation(true),
            LlmPresenceKind::Present
        );
    }
}
