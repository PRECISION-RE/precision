/// Semantic subject of retained merge evidence or an applied resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeSubjectKind {
    /// State of one immutable claim.
    Claim,
    /// Arbitration policy of the manifest.
    Policy,
    /// Explicit recipe selection in one namespace.
    SelectedAnalysis,
    /// Membership of one exact binary input in the manifest.
    Input,
    /// Historical merge of the complete scoped project tree.
    Project,
}
