use super::ProjectionError;
use std::error::Error;
use thiserror::Error;

/// First checked scoped producer failure or original consumer cause.
#[derive(Debug, Error)]
pub enum ProjectionVisitError<Visitor: Error + 'static> {
    /// Original scoped producer or replay refusal.
    #[error("scoped traversal refused")]
    Projection {
        /// Original typed projection cause.
        #[source]
        source: ProjectionError,
    },
    /// Original consumer failure preceding a projection refusal.
    #[error("scoped consumer refused")]
    Visitor {
        /// Original typed consumer cause.
        #[source]
        source: Visitor,
    },
}

impl<Visitor: Error + 'static> From<ProjectionError> for ProjectionVisitError<Visitor> {
    fn from(source: ProjectionError) -> Self {
        Self::Projection { source }
    }
}
