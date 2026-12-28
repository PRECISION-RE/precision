use std::error::Error;

use thiserror::Error;

use crate::ProjectionError;

/// Model validation, workspace admission or scoped delivery refusal.
#[derive(Debug, Error)]
pub enum ModelProjectionError<Domain: Error + 'static> {
    /// Original account refused the checked model workspace.
    #[error("source model workspace admission refused")]
    Scratch(#[from] crate::ScratchRefusal),
    /// Source workspace size cannot be represented by the account.
    #[error("source model workspace size exceeds the account representation")]
    WorkspaceSizeOverflow,
    /// Format preparation or an explicit staged model operation was refused.
    #[error("source model preparation refused")]
    Staging {
        /// Original typed format preparation cause.
        #[source]
        source: crate::SourceStagingError,
    },
    /// Source acquisition or explicit operation capability was refused.
    #[error("source model acquisition refused")]
    Acquisition {
        /// Original typed acquisition/capability cause.
        #[source]
        source: crate::BufferedSourceError,
    },
    /// Original model-owned failure.
    #[error("source model validation failed")]
    Domain {
        /// Original typed schema or domain cause.
        #[source]
        source: Domain,
    },
    /// The model producer violated the common root protocol.
    #[error("source model violated its projection protocol")]
    Protocol {
        /// Original typed protocol cause.
        #[source]
        source: ProjectionError,
    },
    /// The producer of one indexed occurrence violated the common root protocol.
    #[error("source occurrence {index} violated its projection protocol")]
    Occurrence {
        /// Original zero-based occurrence.
        index: usize,
        /// Original typed protocol cause.
        #[source]
        source: ProjectionError,
    },
}

impl<Domain: Error + 'static> ModelProjectionError<Domain> {
    /// Visits managed diagnostics through the original model-owned domain failure.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    pub fn visit_diagnostics(
        &mut self,
        domain: impl FnOnce(
            &mut Domain,
            &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<
            std::ops::ControlFlow<()>,
            crate::SourceDiagnosticFinalizationError,
        >,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Domain { source } => domain(source, visitor),
            Self::Scratch(_)
            | Self::WorkspaceSizeOverflow
            | Self::Staging { .. }
            | Self::Acquisition { .. }
            | Self::Protocol { .. }
            | Self::Occurrence { .. } => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    /// Inspects the original domain failure or the enclosing operational refusal.
    pub fn classify(
        &self,
        domain: impl FnOnce(&Domain) -> crate::SourceFailureClass,
    ) -> crate::SourceFailureClass {
        match self {
            Self::Domain { source } => domain(source),
            Self::Scratch(_)
            | Self::WorkspaceSizeOverflow
            | Self::Staging { .. }
            | Self::Acquisition { .. }
            | Self::Protocol { .. }
            | Self::Occurrence { .. } => crate::SourceFailureClass::Operational,
        }
    }

    /// Maps only the model-owned cause while retaining workspace and delivery failures.
    pub fn map_domain<Mapped: Error + 'static>(
        self,
        map: impl FnOnce(Domain) -> Mapped,
    ) -> ModelProjectionError<Mapped> {
        match self {
            Self::Scratch(source) => ModelProjectionError::Scratch(source),
            Self::WorkspaceSizeOverflow => ModelProjectionError::WorkspaceSizeOverflow,
            Self::Staging { source } => ModelProjectionError::Staging { source },
            Self::Acquisition { source } => ModelProjectionError::Acquisition { source },
            Self::Domain { source } => ModelProjectionError::Domain {
                source: map(source),
            },
            Self::Protocol { source } => ModelProjectionError::Protocol { source },
            Self::Occurrence { index, source } => {
                ModelProjectionError::Occurrence { index, source }
            }
        }
    }
}

impl<Domain: Error + 'static> From<crate::traversal::root_scope::Located>
    for ModelProjectionError<Domain>
{
    fn from(located: crate::traversal::root_scope::Located) -> Self {
        match Self::from(located.cause) {
            Self::Protocol { source } => match located.occurrence {
                Some(index) => Self::Occurrence { index, source },
                None => Self::Protocol { source },
            },
            other => other,
        }
    }
}

impl<Domain: Error + 'static> From<ProjectionError> for ModelProjectionError<Domain> {
    fn from(source: ProjectionError) -> Self {
        match source {
            ProjectionError::Scratch(source) => Self::Scratch(source),
            ProjectionError::WorkspaceSizeOverflow => Self::WorkspaceSizeOverflow,
            ProjectionError::Staging(source) => Self::Staging { source },
            ProjectionError::Acquisition(source) => Self::Acquisition {
                source: crate::BufferedSourceError::Acquisition(source),
            },
            source => Self::Protocol { source },
        }
    }
}

impl<Domain: Error + 'static> From<crate::BufferedSourceError> for ModelProjectionError<Domain> {
    fn from(source: crate::BufferedSourceError) -> Self {
        match source {
            crate::BufferedSourceError::Scratch(source) => Self::Scratch(source),
            crate::BufferedSourceError::WorkspaceSizeOverflow => Self::WorkspaceSizeOverflow,
            source => Self::Acquisition { source },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    #[test]
    fn diagnostic_traversal_delegates_only_the_original_domain() {
        let mut error = ModelProjectionError::Domain {
            source: std::io::Error::from(std::io::ErrorKind::InvalidData),
        };
        let mut calls = 0;
        let result = error.visit_diagnostics(
            |source, _| {
                calls += 1;
                assert_eq!(source.kind(), std::io::ErrorKind::InvalidData);
                Ok(std::ops::ControlFlow::Continue(()))
            },
            &mut |_| panic!("the domain has no diagnostic custody"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Continue(()))));
        assert_eq!(calls, 1);
        let mut error = ModelProjectionError::<std::io::Error>::Occurrence {
            index: 7,
            source: ProjectionError::ZeroRoot,
        };
        let result = error.visit_diagnostics(
            |_, _| panic!("an occurrence protocol failure has no domain"),
            &mut |_| panic!("no diagnostic custody"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Continue(()))));
        assert!(matches!(
            error,
            ModelProjectionError::Occurrence {
                index: 7,
                source: ProjectionError::ZeroRoot
            }
        ));
    }

    #[test]
    fn projection_admission_failures_keep_their_distinct_causes() {
        let refusal = ModelProjectionError::<Infallible>::from(ProjectionError::Scratch(
            crate::ScratchRefusal,
        ));
        assert!(matches!(
            refusal,
            ModelProjectionError::Scratch(crate::ScratchRefusal)
        ));
        let overflow =
            ModelProjectionError::<Infallible>::from(ProjectionError::WorkspaceSizeOverflow);
        assert!(matches!(
            overflow,
            ModelProjectionError::WorkspaceSizeOverflow
        ));
    }

    #[test]
    fn classification_borrows_only_the_actual_domain_cause() {
        let source = std::io::Error::from(std::io::ErrorKind::InvalidData);
        let error = ModelProjectionError::Domain { source };
        let ModelProjectionError::Domain { source } = &error else {
            panic!()
        };
        let address = std::ptr::from_ref(source);
        assert_eq!(
            error.classify(|actual| {
                assert_eq!(std::ptr::from_ref(actual), address);
                crate::SourceFailureClass::SemanticRejection
            }),
            crate::SourceFailureClass::SemanticRejection
        );
        let error = ModelProjectionError::<std::io::Error>::WorkspaceSizeOverflow;
        assert_eq!(
            error.classify(|_| panic!("operational errors have no domain cause")),
            crate::SourceFailureClass::Operational
        );
    }
}
