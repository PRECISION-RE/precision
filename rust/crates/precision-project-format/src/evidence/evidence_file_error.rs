use precision_claims::EvidenceAddress;
use thiserror::Error;

use crate::{RecordError, RecordFileError};

/// Refusal of an evidence file: its bytes, its record content or its write bounds.
#[derive(Debug, Error)]
pub enum EvidenceFileError {
    /// The stored bytes do not hash to the address that names them.
    #[error("the evidence file {} does not hash to its address", .address.identity())]
    Digest {
        /// Address the bytes were read under.
        address: EvidenceAddress,
    },
    /// No stored file carries the address the root or a chunk lists.
    #[error("the evidence file {} is missing", .address.identity())]
    Missing {
        /// Address that was asked for.
        address: EvidenceAddress,
    },
    /// A line of the file is not a canonical record.
    #[error("line {line} of the evidence file {} is refused", .address.identity())]
    Record {
        /// Address the file was read under.
        address: EvidenceAddress,
        /// One-based line number.
        line: usize,
        /// Typed record refusal.
        #[source]
        source: RecordError,
    },
    /// The records cannot be written within the configured bounds.
    #[error("the evidence records cannot be written")]
    Write(#[source] RecordFileError),
    /// The stored bytes are above the pass-memory bound of the read.
    #[error("the evidence file {} is above the read bound", .address.identity())]
    Read {
        /// Address the bytes were read under.
        address: EvidenceAddress,
        /// Typed bound refusal.
        #[source]
        source: precision_resource_bounds::ResourceBoundError,
    },
}
