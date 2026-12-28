use super::super::location::EditionLocation;
use crate::schema::FamilyGeneration;

/// A logical role cannot bind the requested complete physical production.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::storage::editions) enum SourceResolutionError {
    #[error("namespace {namespace:?} has no observed production")]
    MissingObserved {
        namespace: precision_claims::NamespaceId,
    },
    #[error("current source {location:?} has no accepted execution")]
    UnacceptedCurrent { location: EditionLocation },
    #[error("confirmed source {location:?} has no accepted execution")]
    UnacceptedConfirmed { location: EditionLocation },
    #[error("source physical family {actual:?} differs from resolved family {expected:?}")]
    Family {
        expected: FamilyGeneration,
        actual: FamilyGeneration,
    },
    #[error("immutable production key differs from requested {location:?}")]
    ProductionKey { location: EditionLocation },
    #[error("immutable production {location:?} is missing")]
    MissingProduction { location: EditionLocation },
    #[error("immutable production {location:?} has an unexpected producing-attestation row")]
    UnexpectedAttestation { location: EditionLocation },
}
