use std::{convert::Infallible, error::Error};

use precision_binary_model::InputIdentitySourceError;
use precision_error_cause::Cause;
use precision_project_format::{DiagnosticPreparationError, SourceError, StoredRootError};
use precision_wire_model::{
    ProjectionError, ProjectionVisitError, ScratchRefusal, SourceFailureClass,
};

use crate::derived::error::StoredRowCausePreparationError;
use crate::{DerivedError, StoredRowCause};

type BoxedCause = Cause<Box<dyn Error + Send + Sync>>;

/// Preserves the original refusal while a borrowed stored row is live.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived) enum StoredReadRefusal<Admission: Error + 'static> {
    #[error(transparent)]
    Admission(Admission),
    #[error(transparent)]
    ReplayAdmission(Admission),
    #[error(transparent)]
    Projection(ProjectionError),
    #[error(transparent)]
    Scratch(ScratchRefusal),
    #[error(transparent)]
    Initial(SourceError<Infallible, Infallible>),
    #[error(transparent)]
    Replay(SourceError<Infallible, Infallible>),
    #[error(transparent)]
    Identity(InputIdentitySourceError),
    #[error("stored root is not its canonical spelling")]
    NonCanonical,
    #[error("a stored source inspection stopped without its original failure")]
    Unreported,
    #[error(transparent)]
    Row(BoxedCause),
    #[error(transparent)]
    Operational(BoxedCause),
    #[error(transparent)]
    CausePreparation(StoredRowCausePreparationError<Admission>),
    #[error("a stored source model could not establish its disposition")]
    RetainedInspection {
        classification: SourceFailureClass,
        #[source]
        source: StoredRowCause,
    },
}

impl<A: Error + Send + Sync + 'static> StoredReadRefusal<A> {
    pub(in crate::derived) fn initial(source: SourceError<A, Infallible>) -> Self {
        Self::from_source(source, Self::Initial)
    }

    pub(in crate::derived) fn replay(source: SourceError<A, Infallible>) -> Self {
        match Self::from_source(source, Self::Replay) {
            Self::Admission(source) => Self::ReplayAdmission(source),
            refusal => refusal,
        }
    }

    pub(in crate::derived) fn row(source: impl Error + Send + Sync + 'static) -> Self {
        let cause: Box<dyn Error + Send + Sync> = Box::new(source);
        Self::Row(cause.into())
    }

    fn from_source(
        error: SourceError<A, Infallible>,
        store: impl FnOnce(SourceError<Infallible, Infallible>) -> Self,
    ) -> Self {
        let source = match error {
            SourceError::Scratch(source) => return Self::Scratch(source),
            SourceError::UnreportedTypedFailure => SourceError::UnreportedTypedFailure,
            SourceError::Admission { source, .. }
            | SourceError::DiagnosticPreparation {
                source: DiagnosticPreparationError::Admission(source),
                ..
            } => return Self::Admission(source),
            SourceError::DiagnosticPreparation { .. } | SourceError::ScratchPreparation { .. } => {
                // TODO: Prepare this retained refusal under its original diagnostic owner.
                let cause: Box<dyn Error + Send + Sync> = Box::new(error);
                return Self::Operational(cause.into());
            }
            SourceError::Visitor { source, .. } | SourceError::Checkpoint { source, .. } => {
                match source {}
            }
            SourceError::Lexical { offset, source } => SourceError::Lexical { offset, source },
            SourceError::Grammar(source) => SourceError::Grammar(source),
            SourceError::Structure(source) => SourceError::Structure(source),
            SourceError::Allocation {
                offset,
                bytes,
                source,
            } => SourceError::Allocation {
                offset,
                bytes,
                source,
            },
            SourceError::Stopped { offset } => SourceError::Stopped { offset },
            SourceError::Projection { source } => return Self::Projection(source),
            SourceError::Occurrence { index, source } => SourceError::Occurrence { index, source },
            SourceError::Acquisition { source } => SourceError::Acquisition { source },
            SourceError::BufferedDepth {
                offset,
                consumed,
                limit,
            } => SourceError::BufferedDepth {
                offset,
                consumed,
                limit,
            },
            SourceError::InvalidOffset { offset, length } => {
                SourceError::InvalidOffset { offset, length }
            }
        };
        store(source)
    }
}

impl<A: Error + Into<DerivedError> + 'static> From<StoredReadRefusal<A>> for DerivedError {
    fn from(refusal: StoredReadRefusal<A>) -> Self {
        match refusal {
            StoredReadRefusal::Admission(source) => source.into(),
            StoredReadRefusal::ReplayAdmission(source) => match source.into() {
                Self::StoredSource(source) => Self::SourceReplay(source),
                refusal => refusal,
            },
            StoredReadRefusal::Projection(source) => Self::Projection(source),
            StoredReadRefusal::Scratch(source) => Self::SourceScratch(source),
            StoredReadRefusal::Initial(source) => {
                Self::StoredSource(StoredRootError::Source { source })
            }
            StoredReadRefusal::Replay(source) => {
                Self::SourceReplay(StoredRootError::Source { source })
            }
            StoredReadRefusal::Identity(source) => super::field_failure::identity(source),
            StoredReadRefusal::NonCanonical => Self::NonCanonical,
            StoredReadRefusal::Unreported => Self::UnreportedSourceInspection,
            StoredReadRefusal::Row(source) => Self::StoredRow(source),
            StoredReadRefusal::CausePreparation(source) => source.into(),
            StoredReadRefusal::RetainedInspection {
                classification,
                source,
            } => Self::RetainedSourceInspection {
                classification,
                source,
            },
            StoredReadRefusal::Operational(source) => Self::SourceInspection {
                classification: SourceFailureClass::Operational,
                source,
            },
        }
    }
}

impl<A: Error + 'static> From<ProjectionError> for StoredReadRefusal<A> {
    fn from(source: ProjectionError) -> Self {
        Self::Projection(source)
    }
}

impl<A: Error + 'static> From<ProjectionVisitError<Self>> for StoredReadRefusal<A> {
    fn from(failure: ProjectionVisitError<Self>) -> Self {
        match failure {
            ProjectionVisitError::Projection { source } => Self::Projection(source),
            ProjectionVisitError::Visitor { source } => source,
        }
    }
}

impl<A: Error + 'static> From<StoredRowCausePreparationError<A>> for StoredReadRefusal<A> {
    fn from(source: StoredRowCausePreparationError<A>) -> Self {
        Self::CausePreparation(source)
    }
}

pub(super) trait ReplayRefusal<A: Error + Send + Sync + 'static>:
    Error + 'static + From<ProjectionError> + From<StoredRowCausePreparationError<A>>
{
    fn admission(source: A) -> Self;
    fn replay(source: SourceError<A, Infallible>) -> Self;
    fn retained(classification: SourceFailureClass, source: StoredRowCause) -> Self;
    fn unreported() -> Self;
}

impl<A: Error + Send + Sync + Into<DerivedError> + 'static> ReplayRefusal<A> for DerivedError {
    fn admission(source: A) -> Self {
        source.into()
    }

    fn replay(source: SourceError<A, Infallible>) -> Self {
        super::replay_source_failure(source)
    }

    fn retained(classification: SourceFailureClass, source: StoredRowCause) -> Self {
        Self::RetainedSourceInspection {
            classification,
            source,
        }
    }

    fn unreported() -> Self {
        Self::UnreportedSourceInspection
    }
}

impl<A: Error + Send + Sync + 'static> ReplayRefusal<A> for StoredReadRefusal<A> {
    fn admission(source: A) -> Self {
        Self::Admission(source)
    }

    fn replay(source: SourceError<A, Infallible>) -> Self {
        StoredReadRefusal::replay(source)
    }

    fn retained(classification: SourceFailureClass, source: StoredRowCause) -> Self {
        Self::RetainedInspection {
            classification,
            source,
        }
    }

    fn unreported() -> Self {
        Self::Unreported
    }
}
