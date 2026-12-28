mod merge_value_evidence;
mod project_merge_evidence;

pub use merge_value_evidence::MergeValueEvidence;
pub use project_merge_evidence::ProjectMergeEvidence;
mod error;
pub use error::{HistoricalMergeFailure, MergeFileRefusal};
