use super::retention_measure::RetentionMeasure;

/// Fixed facts needed to choose item parts, independent of historical recipe metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NamespacePlanningFacts {
    /// Recorded entry and stored-value memory measures.
    pub(crate) retention: RetentionMeasure,
    /// Recorded current eligibility.
    pub(crate) current: bool,
}
