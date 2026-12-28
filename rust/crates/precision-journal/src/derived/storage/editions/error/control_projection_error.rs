use super::super::identity::EditionIdentity;

/// A bounded control projection contradicts its complete role ownership.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::storage::editions) enum ControlProjectionError {
    #[error("current logical control has no confirmed source")]
    CurrentWithoutConfirmed,
    #[error("current logical control observes {observed:?} but confirms historical {confirmed:?}")]
    CurrentWithHistoricalBaseline {
        observed: EditionIdentity,
        confirmed: EditionIdentity,
    },
    #[error("validated namespace control is not an object")]
    NotObject,
    #[error("validated namespace control {field} edition identity is not text")]
    IdentityNotText { field: &'static str },
    #[error("validated namespace control omitted {field}")]
    Missing { field: &'static str },
}
