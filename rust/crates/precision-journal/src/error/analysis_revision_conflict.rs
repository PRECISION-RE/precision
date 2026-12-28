use crate::AnalysisRevision;
use thiserror::Error;

/// Complete examined analysis view differs from the actual transactional view.
#[derive(Debug, bon::Builder, Error)]
#[error("coherent analysis view changed")]
pub struct AnalysisRevisionConflict {
    /// Exact view supplied by the caller.
    pub expected: AnalysisRevision,
    /// Actual view read by the guarded writer.
    pub actual: AnalysisRevision,
}
