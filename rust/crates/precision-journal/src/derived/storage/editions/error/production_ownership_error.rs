use super::super::location::EditionLocation;

/// An immutable physical source has no matching complete logical role.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::storage::editions) enum ProductionOwnershipError {
    #[error("immutable production {location:?} has no observed or confirmed owner")]
    Unowned { location: EditionLocation },
    #[error("resolved production {actual:?} differs from physical source {expected:?}")]
    Substitution {
        expected: EditionLocation,
        actual: EditionLocation,
    },
}
