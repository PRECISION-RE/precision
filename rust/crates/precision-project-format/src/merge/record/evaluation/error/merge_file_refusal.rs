use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{MergeError, MergeRecordError, MergeSide};

/// Portable canonical-file failure phase; original parser causes remain with the runtime error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MergeFileRefusal {
    /// Canonical merge evidence was refused.
    #[error("merge evidence is refused")]
    Records,
    /// Canonical file-path classification failed.
    #[error("project file path is refused")]
    Path,
    /// An entity version was refused.
    #[error("the {side} entity version is refused")]
    Entity {
        /// Original input position.
        side: MergeSide,
    },
    /// A manifest version was refused.
    #[error("the {side} manifest version is refused")]
    Manifest {
        /// Original input position.
        side: MergeSide,
    },
    /// Complete recomputed entity output was refused.
    #[error("recomputed entity output is refused")]
    WriteEntity,
    /// Complete recomputed manifest output was refused.
    #[error("recomputed manifest output is refused")]
    WriteManifest,
    /// Entity versions name distinct elements.
    #[error("entity versions name distinct elements")]
    ElementMismatch,
    /// Immutable reviews name distinct conflicts.
    #[error("review versions name distinct conflicts")]
    ConflictMismatch,
    /// Versions of one evidence file hold different bytes.
    #[error("evidence versions hold different bytes")]
    EvidenceVersionsDiffer,
    /// A conflict review version was refused.
    #[error("the {side} conflict review is refused")]
    Conflict {
        /// Original input position.
        side: MergeSide,
    },
    /// Complete conflict review output was refused.
    #[error("recomputed conflict review output is refused")]
    WriteConflict,
    /// A merge review version was refused.
    #[error("the {side} merge review is refused")]
    MergeReview {
        /// Original input position.
        side: MergeSide,
    },
    /// Complete merge review output was refused.
    #[error("recomputed merge review output is refused")]
    WriteMergeReview,
}

impl MergeFileRefusal {
    pub(in crate::merge::record) fn try_map_side(
        self,
        map: impl FnOnce(MergeSide) -> Result<MergeSide, MergeRecordError>,
    ) -> Result<Self, MergeRecordError> {
        match self {
            Self::Entity { side } => Ok(Self::Entity { side: map(side)? }),
            Self::Manifest { side } => Ok(Self::Manifest { side: map(side)? }),
            Self::Conflict { side } => Ok(Self::Conflict { side: map(side)? }),
            Self::MergeReview { side } => Ok(Self::MergeReview { side: map(side)? }),
            Self::Records
            | Self::Path
            | Self::WriteEntity
            | Self::WriteManifest
            | Self::ElementMismatch
            | Self::ConflictMismatch
            | Self::EvidenceVersionsDiffer
            | Self::WriteConflict
            | Self::WriteMergeReview => Ok(self),
        }
    }
}

impl From<&MergeError> for MergeFileRefusal {
    fn from(error: &MergeError) -> Self {
        match error {
            MergeError::Records(_) => Self::Records,
            MergeError::Path(_) => Self::Path,
            MergeError::Entity { side, .. } => Self::Entity { side: *side },
            MergeError::Manifest { side, .. } => Self::Manifest { side: *side },
            MergeError::WriteEntity(_) => Self::WriteEntity,
            MergeError::WriteManifest(_) => Self::WriteManifest,
            MergeError::ElementMismatch => Self::ElementMismatch,
            MergeError::ConflictMismatch => Self::ConflictMismatch,
            MergeError::EvidenceVersionsDiffer { .. } => Self::EvidenceVersionsDiffer,
            MergeError::Conflict { side, .. } => Self::Conflict { side: *side },
            MergeError::WriteConflict(_) => Self::WriteConflict,
            MergeError::MergeReview { side, .. } => Self::MergeReview { side: *side },
            MergeError::WriteMergeReview(_) => Self::WriteMergeReview,
        }
    }
}
