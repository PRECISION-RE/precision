use precision_binary_model::InputIdentity;

/// Publication result of a regenerable analyzer payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheWriteOutcome {
    /// The catalogue was rebuilt since the report was produced, so its incarnation differs from the offered key.
    StaleIncarnation {
        /// Incarnation of the actual catalogue, which requires a report produced from it.
        current: InputIdentity,
    },
    /// The candidate was produced from a different complete analysis view.
    CandidateViewChanged {
        /// Actual complete analysis revision at qualification.
        current: crate::AnalysisRevision,
    },
    /// Payload and stamp published durably.
    Stored,
    /// Identical payload under the same stamp already exists.
    Unchanged,
}
