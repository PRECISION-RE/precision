use std::convert::Infallible;
use std::error::Error;

use thiserror::Error;

use super::SourceError;

/// First source, model or caller failure of a scoped model projection.
#[derive(Debug, Error)]
pub enum ModelSourceError<
    Admission: Error + 'static,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static = Infallible,
> {
    /// Original lexical, grammar, admission or source-protocol refusal.
    #[error("model source traversal failed")]
    Source {
        /// Original typed source failure.
        #[source]
        source: SourceError<Admission, Infallible, Checkpoint>,
    },
    /// Original model-owned schema or domain refusal.
    #[error("model source validation failed")]
    Domain {
        /// Original typed model failure.
        #[source]
        source: Domain,
    },
    /// Original caller or sink refusal.
    #[error("model source consumer failed")]
    Visitor {
        /// Original typed caller failure.
        #[source]
        source: Visitor,
    },
}

impl<
    Admission: Error + 'static,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
> ModelSourceError<Admission, Domain, Visitor, Checkpoint>
{
    /// Adds an enclosing domain cause while retaining source and visitor refusals.
    #[must_use]
    pub fn map_domain<Outer: Error + 'static>(
        self,
        wrap: impl FnOnce(Domain) -> Outer,
    ) -> ModelSourceError<Admission, Outer, Visitor, Checkpoint> {
        match self {
            Self::Source { source } => ModelSourceError::Source { source },
            Self::Domain { source } => ModelSourceError::Domain {
                source: wrap(source),
            },
            Self::Visitor { source } => ModelSourceError::Visitor { source },
        }
    }
}

impl<
    Admission: Error + 'static,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
> From<precision_wire_model::ModelProjectionError<Domain>>
    for ModelSourceError<Admission, Domain, Visitor, Checkpoint>
{
    fn from(error: precision_wire_model::ModelProjectionError<Domain>) -> Self {
        use precision_wire_model::ModelProjectionError;
        let source = match error {
            ModelProjectionError::Scratch(source) => SourceError::Scratch(source),
            ModelProjectionError::WorkspaceSizeOverflow => {
                SourceError::from(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)
            }
            ModelProjectionError::Staging { source } => {
                SourceError::from(precision_wire_model::ProjectionError::from(source))
            }
            ModelProjectionError::Domain { source } => return Self::Domain { source },
            ModelProjectionError::Protocol { source } => SourceError::from(source),
            ModelProjectionError::Occurrence { index, source } => {
                SourceError::Occurrence { index, source }
            }
            ModelProjectionError::Acquisition { source } => match source {
                precision_wire_model::BufferedSourceError::Scratch(source) => {
                    SourceError::Scratch(source)
                }
                precision_wire_model::BufferedSourceError::WorkspaceSizeOverflow => {
                    SourceError::from(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)
                }
                source => SourceError::Acquisition { source },
            },
        };
        Self::Source { source }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffered_workspace_overflow_keeps_its_projection_cause() {
        let source = precision_wire_model::ModelProjectionError::<Infallible>::Acquisition {
            source: precision_wire_model::BufferedSourceError::WorkspaceSizeOverflow,
        };
        let error = ModelSourceError::<Infallible, Infallible, Infallible>::from(source);
        assert!(matches!(
            error,
            ModelSourceError::Source {
                source: SourceError::Projection {
                    source: precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
                },
            }
        ));
    }
}
