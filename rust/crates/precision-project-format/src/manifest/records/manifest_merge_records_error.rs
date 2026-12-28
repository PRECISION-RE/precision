use precision_claims::Element;
use thiserror::Error;

use crate::{MergeRecordError, MergeRecordId};

/// Refusal of a manifest's canonical merge evidence collection.
#[derive(Debug, Error)]
pub enum ManifestMergeRecordsError {
    /// Evidence encoding, normalization or resource admission failed.
    #[error("the manifest merge evidence is refused")]
    Record(#[from] MergeRecordError),
    /// An entity subject cannot be carried by the manifest.
    #[error("merge record {record} belongs to entity {element:?}")]
    EntitySubject {
        /// Refused semantic identity.
        record: MergeRecordId,
        /// Entity whose file owns the evidence.
        element: Element,
    },
}
