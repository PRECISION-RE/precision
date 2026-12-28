use precision_error_cause::Cause;
use precision_version_control::RevisionId;
use thiserror::Error;

use crate::{HistoricalMergeError, MergeRecordError};

/// An evaluation attempt lacks authentic metadata or cannot admit its refusal record.
#[derive(Debug, Error)]
pub enum HistoricalMergeAttemptError {
    /// Original metadata is unreadable, mismatched or describes a non-merge.
    #[error("historical evaluation lacks original merge metadata")]
    Input(#[from] HistoricalMergeError),
    /// The original failure cannot fit in a canonical refusal record.
    #[error("cannot record the historical evaluation refusal at {revision}")]
    Record {
        /// Original evaluated merge.
        revision: RevisionId,
        /// Original evaluation failure, retaining its complete source chain.
        evaluation: Cause<Box<HistoricalMergeError>>,
        /// Original refusal-record admission failure.
        #[source]
        source: Cause<Box<MergeRecordError>>,
    },
}
