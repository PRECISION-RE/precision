use std::sync::Arc;

use precision_claims::{ConflictId, EvidenceDigest, NamespaceId};
use precision_error_cause::Cause;
use precision_project_format::{EvidenceFileError, EvidencePath};
use thiserror::Error;

/// An acknowledgement imported successfully, but its evidence could not be verified in the working tree.
/// The journal may still hold the original bytes from a previous checkpoint.
#[derive(Debug, Clone, Error)]
pub enum ReviewEvidenceIssue {
    /// No file at this root or chunk address was admitted from the tree.
    #[error("review {line} of conflict {conflict} requires evidence unavailable at {}", .path.relative_path())]
    Unavailable {
        /// Identity of the conflict file.
        conflict: ConflictId,
        /// One-based line of the acknowledgement in that file.
        line: usize,
        /// First unavailable file required by this reference.
        path: EvidencePath,
    },
    /// A file matched its address but did not yield a readable list of chunks.
    #[error("review {line} of conflict {conflict} cannot read its evidence root at {}", .path.relative_path())]
    Root {
        /// Identity of the conflict file.
        conflict: ConflictId,
        /// One-based line of the acknowledgement in that file.
        line: usize,
        /// The root whose bytes could not be decoded.
        path: EvidencePath,
        /// The original typed read failure.
        #[source]
        source: Cause<Arc<EvidenceFileError>>,
    },
    /// A chunk exists under its correct address but cannot be used as evidence.
    #[error("review {line} of conflict {conflict} cannot read its evidence chunk at {}", .path.relative_path())]
    Chunk {
        /// Identity of the conflict file.
        conflict: ConflictId,
        /// One-based line of the acknowledgement in that file.
        line: usize,
        /// Chunk containing the refused evidence.
        path: EvidencePath,
        /// The original typed read failure.
        #[source]
        source: Cause<Arc<EvidenceFileError>>,
    },
    /// None of the records under the referenced root matches the reviewed namespace and its content.
    #[error("review {line} of conflict {conflict} expected namespace {} with digest {} in {}", .namespace.identity(), .digest.identity(), .path.relative_path())]
    Mismatch {
        /// Identity of the conflict file.
        conflict: ConflictId,
        /// One-based line of the acknowledgement in that file.
        line: usize,
        /// Root of the evidence set.
        path: EvidencePath,
        /// Namespace named by the acknowledgement.
        namespace: NamespaceId,
        /// Content that the reviewer examined.
        digest: EvidenceDigest,
    },
}
