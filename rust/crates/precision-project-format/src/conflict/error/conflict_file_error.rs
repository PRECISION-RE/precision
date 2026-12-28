use crate::RecordFileError;
use precision_claims::ConflictId;
use thiserror::Error;

/// Refused conflict review record, ordering or canonical file admission.
#[derive(Debug, Error)]
pub enum ConflictFileError {
    /// Shared framing, canonical codec or resource refusal.
    #[error("conflict review file is not admitted")]
    File(#[from] RecordFileError),
    /// A retained participant's complete dependencies exceed configured resources.
    #[error("review claim {claim} at line {line} is not admitted")]
    Claim {
        /// One-based canonical review number.
        line: usize,
        /// Intrinsically validated participant identity.
        claim: precision_claims::ClaimId,
        /// Original configured dependency refusal.
        #[source]
        source: precision_error_cause::Cause<Box<precision_claims::ClaimError>>,
    },
    /// Record belongs to another conflict than its file name.
    #[error("review of conflict {found} at line {line} belongs outside file {expected}")]
    ForeignConflict {
        /// One-based line, zero for an in-memory offered review.
        line: usize,
        /// Conflict named by the file.
        expected: ConflictId,
        /// Conflict named by the record.
        found: ConflictId,
    },
    /// Records are duplicated or not strictly ordered by their canonical bytes.
    #[error("conflict review at line {line} is not strictly ordered")]
    OutOfOrder {
        /// One-based rejected line.
        line: usize,
    },
}
