mod comparison;
mod entity;
mod history;
mod manifest;
mod merge_subject_disposition;
mod project;

pub use comparison::MergeValueEvaluation;
pub use entity::{ClaimMergeEvaluation, EntityMergeEvaluation};
pub use history::{
    HistoricalFileVersions, HistoricalMergeBase, HistoricalMergeError, HistoricalMergeInputs,
};
pub use manifest::{
    InputMergeEvaluation, ManifestMergeEvaluation, PolicyMergeEvaluation, SelectionMergeEvaluation,
};
pub use merge_subject_disposition::MergeSubjectDisposition;
pub use project::{
    HistoricalMergeAttempt, HistoricalMergeAttemptError, HistoricalMergeNotEvaluable,
    HistoricalProjectEvaluation, ProjectMergeFindings,
};
mod evidence;
