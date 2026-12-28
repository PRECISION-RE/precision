use thiserror::Error;

use crate::SourceReplayError;

/// First scoped workspace, protocol, preparation, acquisition or replay failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProjectionError {
    /// Original account refused retained projection state.
    #[error("projection workspace admission refused")]
    Scratch(#[from] crate::ScratchRefusal),
    /// Source workspace size cannot be represented by the account.
    #[error("source workspace size exceeds the account representation")]
    WorkspaceSizeOverflow,
    /// A successful local scratch admission omitted its continuation.
    #[error("local scratch admission did not run its continuation")]
    MissingScratchContinuation,
    /// A local scratch admission ran its continuation more than once.
    #[error("local scratch admission repeated its continuation")]
    RepeatedScratchContinuation,
    /// The scratch provider stopped offering progress checks during visitation.
    #[error("local scratch execution checkpoint is unavailable")]
    MissingScratchCheckpoint,
    /// Original bounded format preparation failure.
    #[error("source representation preparation failed")]
    Staging(#[from] crate::SourceStagingError),
    /// Original bounded acquisition failure retained across an infallible callback.
    #[error("source acquisition failed during projection")]
    Acquisition(#[from] crate::BufferedAcquisitionError),
    /// The producer completed without delivering a root.
    #[error("the value producer completed without delivering a root")]
    ZeroRoot,
    /// The producer delivered more than one root.
    #[error("the value producer delivered more than one root")]
    RepeatedRoot,
    /// A construction destination already holds a value.
    #[error("the source construction destination is occupied")]
    ConstructionDestinationOccupied,
    /// The producer stopped with neither a callback stop nor a nested fault.
    #[error("the value producer stopped without a callback stop")]
    ProducerStopped,
    /// The producer continued after the callback stopped.
    #[error("the value producer continued after the callback stopped")]
    ContinueAfterStop,
    /// A typed stop was claimed without its concrete failure.
    #[error("projection stopped without its typed failure")]
    UnreportedTypedFailure,
    /// Replay authority belongs to another scoped source.
    #[error("invalid source replay authority")]
    Replay(#[from] SourceReplayError),
}
