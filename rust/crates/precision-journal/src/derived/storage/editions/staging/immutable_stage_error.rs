use thiserror::Error;

use super::super::location::EditionLocation;
use super::record_id::ImmutableRecordId;
use crate::JournalError;
use crate::schema::FamilyGeneration;

/// Immutable row storage refusal with exact source and reconstructible row identity.
#[derive(Debug, Error)]
pub(in crate::derived::storage::editions) enum ImmutableStageError {
    /// Original resource, emission, checkpoint or storage cause.
    #[error("immutable edition row staging refused")]
    Source(#[from] JournalError),
    /// An immutable key already contains different bytes.
    #[error(
        "immutable source {location:?} record {record:?} differs in physical family {generation:?}"
    )]
    Conflict {
        location: Box<EditionLocation>,
        generation: FamilyGeneration,
        record: ImmutableRecordId,
    },
    /// The engine's address space cannot represent the complete record.
    #[error("immutable record length {length} exceeds the engine address space")]
    RecordLength { length: u64 },
    /// A candidate item cannot form its physical source key.
    #[error("immutable item key refused")]
    ItemKey(#[from] super::super::item_key::EditionItemKeyError),
    /// A candidate secondary index cannot form its physical key.
    #[error("immutable secondary index key refused")]
    IndexKey(#[from] super::super::index_key::EditionIndexKeyError),
    /// Complete source verification could not fit the original operation allowance.
    #[error("staged immutable source remains unverified: {outcome:?}")]
    Unverified {
        outcome: crate::derived::storage::NamespaceUnverified,
    },
    /// An unaccepted source already has an orphan producing attestation.
    #[error("unaccepted immutable source {location:?} has an attestation in family {generation:?}")]
    UnexpectedAttestation {
        location: EditionLocation,
        generation: FamilyGeneration,
    },
    /// An item ordinal exceeds its physical suffix width.
    #[error("immutable item ordinal {index} cannot be represented")]
    Ordinal {
        index: usize,
        #[source]
        source: std::num::TryFromIntError,
    },
}
