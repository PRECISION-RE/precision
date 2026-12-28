/// Whether an immutable historical review still describes current arbitration evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictReviewState {
    /// Exact original evidence and policy still match a current conflict.
    Current,
    /// Reviewed evidence disappeared or changed.
    Superseded,
}
