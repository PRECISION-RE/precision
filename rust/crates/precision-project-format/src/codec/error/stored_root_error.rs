use std::convert::Infallible;
use std::error::Error;

use thiserror::Error;

use super::{CheckedEmissionError, EmissionError, SourceError};

/// Refusal of a stored root by the bounded canonical validation, in the order the stages are checked.
///
/// The complete document is validated before model projection and canonical comparison.
/// Model projection and emission retain the same borrowed source while comparison runs.
#[derive(Debug, Error)]
pub enum StoredRootError<
    Admission: Error + 'static,
    Domain: Error + 'static,
    Checkpoint: Error + 'static = Infallible,
> {
    /// The text is not a document the grammar accepts, or a resource owner refused the validation scratch.
    ///
    /// A resource refusal is a limit, not damage: callers separate it by the [`SourceError::Admission`] variant.
    #[error("stored root source refused")]
    Source {
        /// Original lexical, grammar, admission or source-protocol refusal.
        #[source]
        source: SourceError<Admission, Infallible, Checkpoint>,
    },
    /// Source refusal after the complete document was validated.
    #[error("stored root source replay refused")]
    ReplaySource {
        /// Original source replay refusal.
        #[source]
        source: SourceError<Admission, Infallible, Checkpoint>,
    },
    /// The document is not a value of the declared model.
    #[error("stored root model refused")]
    Model {
        /// Original model-owned schema or domain refusal.
        #[source]
        source: Domain,
    },
    /// The value cannot be written in the canonical emission, for example a number outside the safe range.
    #[error("stored root emission refused")]
    Emission {
        /// Original emission refusal.
        #[source]
        source: EmissionError,
    },
    /// The checked emission or its original admission or checkpoint refused.
    #[error("stored root checked emission refused")]
    CheckedEmission {
        /// Original typed emission, admission or checkpoint cause.
        #[source]
        source: CheckedEmissionError<Admission, Checkpoint>,
    },
    /// The value is valid and emits, but the stored text is not the canonical spelling of it.
    #[error("stored root is not its canonical spelling")]
    NotCanonical,
}

impl<A: Error + 'static, D: Error + 'static, C: Error + 'static> StoredRootError<A, D, C> {
    /// Wraps the domain of a detached model without altering source or emission refusals.
    pub fn map_domain<E: Error + 'static>(
        self,
        map: impl FnOnce(D) -> E,
    ) -> StoredRootError<A, E, C> {
        match self {
            Self::Source { source } => StoredRootError::Source { source },
            Self::ReplaySource { source } => StoredRootError::ReplaySource { source },
            Self::Model { source } => StoredRootError::Model {
                source: map(source),
            },
            Self::Emission { source } => StoredRootError::Emission { source },
            Self::CheckedEmission { source } => StoredRootError::CheckedEmission { source },
            Self::NotCanonical => StoredRootError::NotCanonical,
        }
    }
}
