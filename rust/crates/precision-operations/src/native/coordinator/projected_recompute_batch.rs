use super::{RecomputeFailure, RecomputeResult};

/// Original coordinator outcomes and pre-publication projections of successful invocations.
#[derive(Debug, bon::Builder)]
pub struct ProjectedRecomputeBatch<T> {
    /// Every completed outcome and the original global stop, when present.
    pub outcomes: Result<Vec<RecomputeResult>, RecomputeFailure>,
    /// One projection per successful outcome, in the same order, including stale publications.
    pub projections: Vec<T>,
}
