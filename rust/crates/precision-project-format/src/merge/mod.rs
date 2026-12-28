mod claim_state;
mod conflict_merge;
pub use conflict_merge::ConflictMerge;
mod entity;
mod error;
mod evaluation;
mod file;
mod immutable_records;
mod manifest_conflict;
mod manifest_merge;
mod merge_conflict;
mod merge_side;
mod record;
pub(crate) use record::canonical_records;

pub use claim_state::ClaimState;
pub use entity::EntityMerge;
pub use error::MergeError;
pub use evaluation::{
    ClaimMergeEvaluation, EntityMergeEvaluation, HistoricalFileVersions, HistoricalMergeAttempt,
    HistoricalMergeAttemptError, HistoricalMergeBase, HistoricalMergeError, HistoricalMergeInputs,
    HistoricalMergeNotEvaluable, HistoricalProjectEvaluation, InputMergeEvaluation,
    ManifestMergeEvaluation, MergeSubjectDisposition, MergeValueEvaluation, PolicyMergeEvaluation,
    ProjectMergeFindings, SelectionMergeEvaluation,
};
pub use file::FileMerge;
pub use manifest_conflict::ManifestConflict;
pub use manifest_merge::ManifestMerge;
pub use merge_conflict::MergeConflict;
pub use merge_side::MergeSide;
pub use record::{
    HistoricalMergeFailure, MergeEvidence, MergeFileRefusal, MergeProvenance, MergeRecord,
    MergeRecordError, MergeRecordId, MergeRecordIdParseError, MergeRecordSetMerge,
    MergeSubjectKind, MergeValueEvidence, ProjectMergeEvidence,
};
