use thiserror::Error;

use crate::{BufferedAcquisitionError, ProjectionError, SourceReplayError};

/// Typed acquisition failure or original checked projection/replay fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BufferedSourceError {
    /// Original account refused retained projection state.
    #[error("buffered source workspace admission refused")]
    Scratch(#[from] crate::ScratchRefusal),
    /// Source workspace size cannot be represented by the account.
    #[error("buffered source workspace size exceeds the account representation")]
    WorkspaceSizeOverflow,
    /// Original representation preparation refusal crossing acquired traversal.
    #[error("buffered source representation preparation refused")]
    Staging(#[from] crate::SourceStagingError),
    /// Original acquisition/capability cause.
    #[error("buffered source acquisition refused")]
    Acquisition(#[from] BufferedAcquisitionError),
    /// Original projection protocol failure.
    #[error("invalid buffered source projection protocol")]
    Protocol(#[source] ProjectionError),
    /// Original replay authority refusal.
    #[error("buffered source replay refused")]
    Replay(#[from] SourceReplayError),
    /// A typed stop was claimed without its concrete acquisition failure.
    #[error("buffered acquisition stopped without its typed failure")]
    UnreportedTypedFailure,
}

impl From<ProjectionError> for BufferedSourceError {
    fn from(source: ProjectionError) -> Self {
        match source {
            ProjectionError::Scratch(source) => Self::Scratch(source),
            ProjectionError::WorkspaceSizeOverflow => Self::WorkspaceSizeOverflow,
            ProjectionError::Staging(source) => Self::Staging(source),
            ProjectionError::Acquisition(source) => Self::Acquisition(source),
            ProjectionError::Replay(source) => Self::Replay(source),
            ProjectionError::UnreportedTypedFailure => Self::UnreportedTypedFailure,
            source => Self::Protocol(source),
        }
    }
}

impl From<BufferedSourceError> for ProjectionError {
    fn from(source: BufferedSourceError) -> Self {
        match source {
            BufferedSourceError::Scratch(source) => Self::Scratch(source),
            BufferedSourceError::WorkspaceSizeOverflow => Self::WorkspaceSizeOverflow,
            BufferedSourceError::Staging(source) => Self::Staging(source),
            BufferedSourceError::Acquisition(source) => Self::Acquisition(source),
            BufferedSourceError::Protocol(source) => source,
            BufferedSourceError::Replay(source) => Self::Replay(source),
            BufferedSourceError::UnreportedTypedFailure => Self::UnreportedTypedFailure,
        }
    }
}

impl BufferedSourceError {
    /// Visits managed diagnostic custody in this source failure.
    ///
    /// # Errors
    /// This failure contains no managed diagnostic custody and does not refuse traversal.
    pub fn visit_diagnostics(
        &mut self,
        _visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match self {
            Self::Scratch(_)
            | Self::WorkspaceSizeOverflow
            | Self::Staging(_)
            | Self::Acquisition(_)
            | Self::Protocol(_)
            | Self::Replay(_)
            | Self::UnreportedTypedFailure => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    pub(crate) fn record_refusal(self) -> Self {
        crate::traversal::root_scope::record_fault(self.into()).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_traversal_preserves_the_acquisition_cause() {
        let mut source = BufferedSourceError::Acquisition(BufferedAcquisitionError::UnacquiredNode);
        let mut visitor = |_| panic!("acquisition failure owns no diagnostic custody");
        assert!(
            source
                .visit_diagnostics(&mut visitor)
                .unwrap()
                .is_continue()
        );
        assert_eq!(
            source,
            BufferedSourceError::Acquisition(BufferedAcquisitionError::UnacquiredNode)
        );
    }
}
