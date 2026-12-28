use std::collections::TryReserveError;
use std::convert::Infallible;
use std::error::Error;

use thiserror::Error;

use super::{GrammarError, SourceStructureError};

/// Typed lexical, grammar, internal delivery, resource or caller refusal.
#[derive(Debug, Error)]
pub enum SourceError<
    Admission: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static = Infallible,
> {
    /// Model workspace refusal without a separately recorded format admission cause.
    #[error("source model workspace admission refused")]
    Scratch(#[source] precision_wire_model::ScratchRefusal),
    /// A typed stop was claimed without returning its cause.
    #[error("source typed stop has no returned cause")]
    UnreportedTypedFailure,
    /// Original lexical cause with its source-relative offset preserved.
    #[error("malformed JSON token at byte {offset}")]
    Lexical {
        /// Absolute byte offset in the complete source.
        offset: usize,
        /// Original standard or surrogate source chain.
        #[source]
        source: justjson::Error,
    },
    /// The lexical token cannot occur in the current grammar state.
    #[error("invalid JSON grammar")]
    Grammar(#[from] GrammarError),
    /// Internal source delivery violates completed grammar state.
    #[error("invalid internal source structure")]
    Structure(#[from] SourceStructureError),
    /// The configured resource owner refused scratch growth.
    #[error("source scratch admission refused at byte {offset}")]
    Admission {
        /// Token whose processing requested the resource.
        offset: usize,
        /// Original typed resource or checked-run refusal.
        #[source]
        source: Admission,
    },
    /// Original refusal while preparing independently retained diagnostic backing.
    #[error("source diagnostic preparation refused at byte {offset}")]
    DiagnosticPreparation {
        /// Source offset at preparation.
        offset: usize,
        /// Original admission, layout, allocation or transfer refusal.
        #[source]
        source: super::super::DiagnosticPreparationError<Admission>,
    },
    /// Original refusal while preparing one independent source scratch grant.
    #[error("source scratch preparation refused at byte {offset}")]
    ScratchPreparation {
        /// Source offset at preparation.
        offset: usize,
        /// Original admission, layout, allocation or transfer refusal.
        #[source]
        source: super::super::ScratchReservationError<Admission>,
    },
    /// An admitted allocation could not be fulfilled.
    #[error("source scratch allocation of {bytes} bytes failed at byte {offset}")]
    Allocation {
        /// Token whose processing required the allocation.
        offset: usize,
        /// Requested new capacity in bytes.
        bytes: u64,
        /// Original allocator refusal.
        #[source]
        source: TryReserveError,
    },
    /// Original caller failure, distinct from cancellation.
    #[error("source visitor failed at byte {offset}")]
    Visitor {
        /// Token delivered to the failing caller.
        offset: usize,
        /// Original caller failure.
        #[source]
        source: Visitor,
    },
    /// Original caller checkpoint failure during token scanning or replay.
    #[error("source checkpoint failed at byte {offset}")]
    Checkpoint {
        /// Absolute byte offset in the complete source.
        offset: usize,
        /// Original caller checkpoint failure.
        #[source]
        source: Checkpoint,
    },
    /// The caller explicitly stopped without a completed validation.
    #[error("source traversal stopped at byte {offset}")]
    Stopped {
        /// Token at which the caller stopped.
        offset: usize,
    },
    /// Original scoped protocol, workspace size, preparation, acquisition or replay refusal.
    #[error("source projection refused")]
    Projection {
        /// Original typed scoped projection failure.
        #[source]
        source: precision_wire_model::ProjectionError,
    },
    /// The scoped protocol failed inside one indexed occurrence, which keeps its location.
    #[error("source occurrence {index} projection refused")]
    Occurrence {
        /// Original zero-based occurrence.
        index: usize,
        /// Original typed scoped projection failure.
        #[source]
        source: precision_wire_model::ProjectionError,
    },
    /// Explicit source acquisition or model capability was refused.
    #[error("source acquisition refused")]
    Acquisition {
        /// Original typed acquired-source failure.
        #[source]
        source: precision_wire_model::BufferedSourceError,
    },
    /// Generic buffered acquisition exhausted the owned decoder's physical container budget.
    #[error("buffered JSON container depth {consumed} reaches limit {limit} at byte {offset}")]
    BufferedDepth {
        /// Opening token refused before typed payload conversion.
        offset: usize,
        /// Complete physical container depth, including enclosing typed containers.
        consumed: usize,
        /// Owned generic decoder recursion limit.
        limit: usize,
    },
    /// Replay starts outside the borrowed source.
    #[error("source replay offset {offset} exceeds length {length}")]
    InvalidOffset {
        /// Requested absolute replay offset.
        offset: usize,
        /// Complete source length.
        length: usize,
    },
}

impl<Admission: Error + 'static, Visitor: Error + 'static>
    SourceError<Admission, Visitor, Infallible>
{
    pub(crate) fn with_checkpoint_error<Checkpoint: Error + 'static>(
        self,
    ) -> SourceError<Admission, Visitor, Checkpoint> {
        match self {
            Self::Scratch(source) => SourceError::Scratch(source),
            Self::UnreportedTypedFailure => SourceError::UnreportedTypedFailure,
            Self::Lexical { offset, source } => SourceError::Lexical { offset, source },
            Self::Grammar(source) => SourceError::Grammar(source),
            Self::Structure(source) => SourceError::Structure(source),
            Self::Admission { offset, source } => SourceError::Admission { offset, source },
            Self::DiagnosticPreparation { offset, source } => {
                SourceError::DiagnosticPreparation { offset, source }
            }
            Self::ScratchPreparation { offset, source } => {
                SourceError::ScratchPreparation { offset, source }
            }
            Self::Allocation {
                offset,
                bytes,
                source,
            } => SourceError::Allocation {
                offset,
                bytes,
                source,
            },
            Self::Visitor { offset, source } => SourceError::Visitor { offset, source },
            Self::Checkpoint { source, .. } => match source {},
            Self::Stopped { offset } => SourceError::Stopped { offset },
            Self::Projection { source } => SourceError::Projection { source },
            Self::Occurrence { index, source } => SourceError::Occurrence { index, source },
            Self::Acquisition { source } => SourceError::Acquisition { source },
            Self::BufferedDepth {
                offset,
                consumed,
                limit,
            } => SourceError::BufferedDepth {
                offset,
                consumed,
                limit,
            },
            Self::InvalidOffset { offset, length } => SourceError::InvalidOffset { offset, length },
        }
    }
}

impl<Admission: Error + 'static, Visitor: Error + 'static, Checkpoint: Error + 'static>
    SourceError<Admission, Visitor, Checkpoint>
{
    /// Separates the original checkpoint failure from all other source refusals.
    ///
    /// # Errors
    /// The source-relative offset and original checkpoint failure.
    pub fn separate_checkpoint(
        self,
    ) -> Result<SourceError<Admission, Visitor>, (usize, Checkpoint)> {
        Ok(match self {
            Self::Scratch(source) => SourceError::Scratch(source),
            Self::UnreportedTypedFailure => SourceError::UnreportedTypedFailure,
            Self::Lexical { offset, source } => SourceError::Lexical { offset, source },
            Self::Grammar(source) => SourceError::Grammar(source),
            Self::Structure(source) => SourceError::Structure(source),
            Self::Admission { offset, source } => SourceError::Admission { offset, source },
            Self::DiagnosticPreparation { offset, source } => {
                SourceError::DiagnosticPreparation { offset, source }
            }
            Self::ScratchPreparation { offset, source } => {
                SourceError::ScratchPreparation { offset, source }
            }
            Self::Allocation {
                offset,
                bytes,
                source,
            } => SourceError::Allocation {
                offset,
                bytes,
                source,
            },
            Self::Visitor { offset, source } => SourceError::Visitor { offset, source },
            Self::Checkpoint { offset, source } => return Err((offset, source)),
            Self::Stopped { offset } => SourceError::Stopped { offset },
            Self::Projection { source } => SourceError::Projection { source },
            Self::Occurrence { index, source } => SourceError::Occurrence { index, source },
            Self::Acquisition { source } => SourceError::Acquisition { source },
            Self::BufferedDepth {
                offset,
                consumed,
                limit,
            } => SourceError::BufferedDepth {
                offset,
                consumed,
                limit,
            },
            Self::InvalidOffset { offset, length } => SourceError::InvalidOffset { offset, length },
        })
    }
}

impl<Admission: Error + 'static, Visitor: Error + 'static, Checkpoint: Error + 'static>
    From<precision_wire_model::ProjectionError> for SourceError<Admission, Visitor, Checkpoint>
{
    fn from(source: precision_wire_model::ProjectionError) -> Self {
        match source {
            precision_wire_model::ProjectionError::Scratch(source) => Self::Scratch(source),
            source => Self::Projection { source },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SourceError;
    use std::convert::Infallible;

    #[test]
    fn widening_checkpoint_type_keeps_the_original_admission_and_offset() {
        let original: SourceError<std::io::Error, Infallible> = SourceError::Admission {
            offset: 17,
            source: std::io::Error::from(std::io::ErrorKind::OutOfMemory),
        };
        let widened: SourceError<std::io::Error, Infallible, std::io::Error> =
            original.with_checkpoint_error();
        assert!(
            matches!(widened, SourceError::Admission { offset: 17, source } if source.kind() == std::io::ErrorKind::OutOfMemory)
        );
    }

    #[test]
    fn separating_checkpoint_preserves_its_offset_and_original_cause() {
        let original: SourceError<std::io::Error, Infallible, std::io::Error> =
            SourceError::Checkpoint {
                offset: 23,
                source: std::io::Error::from(std::io::ErrorKind::TimedOut),
            };
        let (offset, cause) = original.separate_checkpoint().unwrap_err();
        assert_eq!(offset, 23);
        assert_eq!(cause.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn separating_checkpoint_keeps_an_independent_admission_failure() {
        let original: SourceError<std::io::Error, Infallible, std::io::Error> =
            SourceError::Admission {
                offset: 17,
                source: std::io::Error::from(std::io::ErrorKind::OutOfMemory),
            };
        let retained = original.separate_checkpoint().unwrap();
        assert!(
            matches!(retained, SourceError::Admission { offset: 17, source } if source.kind() == std::io::ErrorKind::OutOfMemory)
        );
    }
}
