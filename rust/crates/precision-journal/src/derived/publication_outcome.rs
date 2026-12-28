use super::AnalysisRevision;
use serde::Serialize;

/// Atomic namespace replacement outcome after host acceptance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PublicationOutcome {
    /// Current metadata and support changed.
    Stored {
        /// Actual post-publication coherent stamp.
        revision: AnalysisRevision,
    },
    /// All observable recipe, certificate and output semantics were equal.
    Unchanged {
        /// Preserved coherent stamp.
        revision: AnalysisRevision,
    },
    /// Actual current input view differs from the execution view.
    Stale {
        /// Current coherent stamp.
        revision: AnalysisRevision,
    },
    /// Complete publication retained outside current support.
    Excluded {
        /// Actual resulting coherent stamp.
        revision: AnalysisRevision,
    },
}
