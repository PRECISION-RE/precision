use precision_binary_model::StageAddress;
use thiserror::Error;

use crate::claims::ClaimId;
use crate::value::{FunctionBodyError, SwitchLayoutError};

/// Rejection of a claim that is not well formed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ClaimError {
    /// Resolution metadata is incompatible with its source or assertion scope.
    #[error("resolution assertion rejected: {0}")]
    Decision(#[from] crate::ClaimDecisionError),
    /// A scoped decision membership belongs to another image stage.
    #[error("decision subject {element:?} and member {member:?} belong to different image stages")]
    DecisionMemberStageMismatch {
        /// Addressed decision subject.
        element: StageAddress,
        /// Member in an unrelated image stage.
        member: crate::ConflictMember,
    },
    /// An address-only assertion names a semantic type instead.
    #[error("{kind:?} requires a binary address, not semantic type {type_id}")]
    AddressRequired {
        /// Address-only fact kind.
        kind: crate::FactKind,
        /// Independent type supplied as the subject.
        type_id: precision_types::TypeId,
    },
    /// A table layout is inconsistent with its dispatch instruction.
    #[error("{0}")]
    SwitchLayout(#[from] SwitchLayoutError),
    /// A switch destination belongs to another image stage than its dispatch.
    #[error("switch dispatch {element:?} and target {target:?} belong to different image stages")]
    SwitchTargetStageMismatch {
        /// Dispatch address and image stage.
        element: StageAddress,
        /// Destination in a different image stage.
        target: StageAddress,
    },
    /// A reference destination belongs to another image stage than its source.
    #[error("reference source {element:?} and target {target:?} belong to different image stages")]
    ReferenceStageMismatch {
        /// Source address and image stage.
        element: StageAddress,
        /// Destination in a different image stage.
        target: StageAddress,
    },
    /// A target set mixes the call site's address space with another image stage.
    #[error("call site {element:?} and target {target:?} belong to different image stages")]
    TargetStageMismatch {
        /// Call site's address and image stage.
        element: StageAddress,
        /// Target in a different image stage.
        target: StageAddress,
    },
    /// Function coverage is inconsistent with its claimed entry.
    #[error("{0}")]
    FunctionBody(#[from] FunctionBodyError),
    /// The claim declares more dependencies than allowed.
    #[error("a claim declares {count} dependencies, the limit is {max}")]
    TooManyDependencies {
        /// Dependencies declared.
        count: u64,
        /// Most dependencies allowed.
        max: u64,
        /// Original configured entry-count refusal.
        #[source]
        source: precision_resource_bounds::ResourceBoundError,
    },
    /// Retained dependency storage exceeds its configured resource budget.
    #[error("claim dependency storage is not admitted: {0}")]
    DependencyResource(#[source] precision_resource_bounds::ResourceBoundError),
    /// The consuming run refused an undeclared resource or invalid role.
    #[error("claim dependency admission refused: {0}")]
    ResourceAdmission(#[source] precision_resource_bounds::ResourceRunError),
    /// The identifier a claim carries is not the one its content derives.
    #[error("the claim carries the identifier {declared} but its content derives {derived}")]
    IdMismatch {
        /// Identifier the claim carries.
        declared: ClaimId,
        /// Identifier derived from the content.
        derived: ClaimId,
    },
}

impl From<precision_resource_bounds::ResourceBoundError> for ClaimError {
    fn from(source: precision_resource_bounds::ResourceBoundError) -> Self {
        match source {
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::EntryCount,
                limit,
                attempted,
            } => Self::TooManyDependencies {
                count: attempted,
                max: limit,
                source,
            },
            _ => Self::DependencyResource(source),
        }
    }
}

impl From<precision_resource_bounds::ResourceRunError> for ClaimError {
    fn from(cause: precision_resource_bounds::ResourceRunError) -> Self {
        match cause {
            precision_resource_bounds::ResourceRunError::Resource(cause) => Self::from(cause),
            cause => Self::ResourceAdmission(cause),
        }
    }
}
