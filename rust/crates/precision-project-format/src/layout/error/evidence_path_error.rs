use precision_binary_model::InputIdentityParseError;
use thiserror::Error;

/// Rejection of a path that does not name a content-addressed evidence file.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EvidencePathError {
    /// The path is not `precision/evidence/<shard>/<shard>/<address>.jsonl` in its components.
    #[error("{path:?} is not an evidence file path")]
    NotAnEvidencePath {
        /// The path read.
        path: String,
    },
    /// The file name does not carry the canonical record extension.
    #[error("{component:?} lacks the evidence file extension")]
    FileExtension {
        /// The file name read.
        component: String,
    },
    /// The file name is not the lowercase hexadecimal spelling of an address.
    #[error("{component:?} is not an evidence address")]
    Address {
        /// The file name read.
        component: String,
        /// Typed identity rejection.
        #[source]
        source: InputIdentityParseError,
    },
    /// A shard directory does not spell the leading characters of the address it contains.
    #[error("{component:?} is not the shard of its evidence address")]
    Shard {
        /// The directory name read.
        component: String,
    },
}
