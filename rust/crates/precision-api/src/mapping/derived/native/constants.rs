/// Method that accepts drifted native output as its namespace's new baseline.
pub(super) const CONFIRMING_OPERATION: &str = "ConfirmDriftedNativeAnalysis";
/// Method that accepts the candidate output of a namespace without a trusted baseline as its new baseline.
pub(super) const RECOVERY_CONFIRMING_OPERATION: &str = "ConfirmRecoveredNativeAnalysis";
/// What releases a namespace held out of current support by a lowered entry count.
pub(super) const ENTRY_COUNT_RETENTION_REMEDY: &str = "raise the bound, or recompute the namespace with ProduceNativeAnalysis for its selected request";
/// What releases a namespace held out of current support by a lowered pass memory: a row it stores may exceed the pass
/// memory, which no recompute of the namespace can lower, so only the bound is promised.
pub(super) const PASS_MEMORY_RETENTION_REMEDY: &str =
    "raise the pass memory to at least the figure the namespace retains";

/// What releases a namespace held out of current support by `limit`.
pub(super) const fn retention_remedy(limit: precision_journal::RetentionLimit) -> &'static str {
    match limit {
        precision_journal::RetentionLimit::EntryCount => ENTRY_COUNT_RETENTION_REMEDY,
        precision_journal::RetentionLimit::PassMemory => PASS_MEMORY_RETENTION_REMEDY,
    }
}
