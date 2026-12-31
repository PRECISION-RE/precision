use precision_binary_model::InputIdentity;
use precision_project_format::RecordError;
use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

/// Failure to encode, read or admit a derived-cache namespace.
#[derive(Debug, Error)]
pub enum CacheError {
    /// Row stamp could not be encoded.
    #[error("derived cache row stamp cannot be encoded")]
    StampEncoding(#[source] RecordError),
    /// The stamp of a row is malformed or noncanonical, so it attests nothing about the payload beside it.
    #[error("stored report {publication} has a damaged stamp beside content {content}")]
    DamagedStamp {
        /// The namespace and the stored stamp bytes.
        publication: InputIdentity,
        /// The bytes of the payload in the row.
        content: InputIdentity,
        /// Why the stamp does not decode, retained for local diagnostics.
        #[source]
        source: RecordError,
    },
    /// The payload bytes differ from the publication identified by the stamp.
    #[error("stored report {publication} has unexpected content {content}")]
    ContentMismatch {
        /// The namespace and its exact publication.
        publication: InputIdentity,
        /// The bytes found in the row.
        content: InputIdentity,
    },
    /// Live cache storage exceeds a configured resource budget.
    #[error("the derived cache exceeds its resource budget")]
    Bound(#[from] ResourceBoundError),
    /// Canonical namespace identity cannot be encoded.
    #[error("the derived cache namespace cannot be encoded")]
    NamespaceEncoding(#[source] RecordError),
    /// The cumulative storage size cannot be represented.
    #[error("derived cache accounting overflows at {current} plus {additional}")]
    AccountingOverflow {
        /// Storage already accounted for, in bytes.
        current: u64,
        /// Additional storage, in bytes.
        additional: u64,
    },
    /// Another live cache namespace cannot be counted.
    #[error("derived cache namespace count overflows at {current}")]
    CountOverflow {
        /// Namespaces already counted.
        current: u64,
    },
    /// The write order of the newest cache row cannot be represented.
    #[error("derived cache write order overflows at {current}")]
    WriteOrderOverflow {
        /// Highest write order already stored.
        current: u64,
    },
}
