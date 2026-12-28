use precision_version_control::MergeDriverRegistration;

/// What the merge driver entry of a configuration requires, decided on the content read.
pub(super) enum MergeDriverPlan {
    /// The entry needs no write; the outcome is the one it reports.
    Keep(MergeDriverRegistration),
    /// The entry must be written; the outcome is the one the write reports.
    Write(MergeDriverRegistration),
}
