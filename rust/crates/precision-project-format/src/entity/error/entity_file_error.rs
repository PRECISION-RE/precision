use precision_claims::{ClaimId, Element};
use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

use crate::codec::RecordError;
use crate::{MergeRecordError, MergeRecordId};

/// Rejection of an entity file, or of the claims offered for one.
#[derive(Debug, Error)]
pub enum EntityFileError {
    /// A bound on the size or the record count of a project file was reached.
    #[error("the entity file exceeds a resource bound")]
    Bound(#[from] ResourceBoundError),
    /// Complete claim dependencies exceed the effective policy.
    #[error("claim {claim} at line {line} is not admitted")]
    Claim {
        /// One-based canonical record number.
        line: usize,
        /// Intrinsically validated claim identity.
        claim: ClaimId,
        /// Original configured dependency refusal.
        #[source]
        source: precision_error_cause::Cause<Box<precision_claims::ClaimError>>,
    },
    /// The file holds neither a claim nor a merge record.
    #[error("the entity file holds no record")]
    Empty,
    /// The last record is not terminated by a line feed.
    #[error("the last record is not terminated by a line feed")]
    MissingFinalNewline,
    /// A line holds no record.
    #[error("line {line} holds no record")]
    BlankLine {
        /// One-based number of the line.
        line: usize,
    },
    /// A line is not a canonical entity record.
    #[error("line {line} is not a canonical entity record")]
    Record {
        /// One-based number of the line.
        line: usize,
        /// Why the line is refused.
        #[source]
        source: RecordError,
    },
    /// Two copies of one claim identity differ in their content, so neither is kept silently.
    #[error("the claim {claim} is held twice with different content")]
    ConflictingClaim {
        /// One-based number of the line, zero for a claim offered in memory.
        line: usize,
        /// The claim identity the copies share.
        claim: ClaimId,
    },
    /// A claim is about another element than the file.
    #[error("the claim {claim} of line {line} is about another element than the file")]
    ForeignElement {
        /// One-based number of the line, zero for a claim offered in memory.
        line: usize,
        /// The claim.
        claim: ClaimId,
    },
    /// Claims are not strictly ordered by identifier.
    #[error("the claim {claim} of line {line} does not come after the previous claim")]
    OutOfOrder {
        /// One-based number of the line.
        line: usize,
        /// The claim.
        claim: ClaimId,
    },
    /// A merge line has invalid evidence or exceeds its record budget.
    #[error("merge record at line {line} is refused")]
    MergeRecord {
        /// One-based line number, zero for records offered in memory.
        line: usize,
        /// Original evidence, canonical or configured bound refusal.
        #[source]
        source: precision_error_cause::Cause<Box<MergeRecordError>>,
    },
    /// A merge record belongs to another canonical carrier.
    #[error("merge record {record} at line {line} belongs to another carrier")]
    ForeignMergeRecord {
        /// One-based line number, zero for a record offered in memory.
        line: usize,
        /// Refused semantic identity.
        record: MergeRecordId,
        /// Actual entity subject, absent for a manifest member.
        found: Option<Element>,
    },
    /// Merge identities are not strictly increasing.
    #[error("merge record {record} at line {line} does not follow the previous identity")]
    MergeRecordOutOfOrder {
        /// One-based line number.
        line: usize,
        /// Repeated or out-of-order identity.
        record: MergeRecordId,
    },
    /// A claim appears after the merge-record section.
    #[error("claim {claim} at line {line} follows a merge record")]
    ClaimAfterMergeRecord {
        /// One-based line number.
        line: usize,
        /// Claim appearing after the claim section.
        claim: ClaimId,
    },
}

impl From<crate::RecordFileError> for EntityFileError {
    fn from(error: crate::RecordFileError) -> Self {
        match error {
            crate::RecordFileError::Bound(source) => Self::Bound(source),
            crate::RecordFileError::Empty => Self::Empty,
            crate::RecordFileError::MissingFinalNewline => Self::MissingFinalNewline,
            crate::RecordFileError::BlankLine { line } => Self::BlankLine { line },
            crate::RecordFileError::Record { line, source } => Self::Record { line, source },
        }
    }
}
