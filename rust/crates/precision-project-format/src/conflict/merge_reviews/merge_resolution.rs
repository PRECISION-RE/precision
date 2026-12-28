use precision_claims::{Policy, SelectedAnalysis};
use serde::{Deserialize, Serialize};

use super::MergeReviewError;
use crate::{ClaimState, MergeEvidence, MergeSubjectKind};

/// Exact applied choice retained by an immutable merge review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MergeResolution {
    /// Retain or remove the reviewed immutable claim.
    Claim {
        /// Applied active, retracted or absent state.
        state: ClaimState,
    },
    /// Apply one of the reviewed arbitration policies.
    Policy {
        /// Complete effective policy.
        value: Box<Policy>,
    },
    /// Apply a reviewed recipe selection or leave the namespace unselected.
    SelectedAnalysis {
        /// Complete selection with its original attribution, absent when unselected.
        value: Option<Box<SelectedAnalysis>>,
    },
    /// Include or remove the reviewed exact binary input.
    Input {
        /// Applied manifest membership.
        present: bool,
    },
}

impl MergeResolution {
    /// Semantic subject changed by this action.
    #[must_use]
    pub const fn subject_kind(&self) -> MergeSubjectKind {
        match self {
            Self::Claim { .. } => MergeSubjectKind::Claim,
            Self::Policy { .. } => MergeSubjectKind::Policy,
            Self::SelectedAnalysis { .. } => MergeSubjectKind::SelectedAnalysis,
            Self::Input { .. } => MergeSubjectKind::Input,
        }
    }

    pub(super) fn validate_for(&self, evidence: &MergeEvidence) -> Result<(), MergeReviewError> {
        match (self, evidence) {
            (
                Self::Claim { .. },
                MergeEvidence::ClaimDeletion { .. } | MergeEvidence::ClaimEvaluation { .. },
            )
            | (Self::Input { .. }, MergeEvidence::InputEvaluation { .. }) => Ok(()),
            (Self::Policy { value }, MergeEvidence::Policy { kept, values, .. }) => {
                validate_policy(value, std::iter::once(kept.as_ref()).chain(values))
            }
            (Self::Policy { value }, MergeEvidence::PolicyEvaluation { base, comparison }) => {
                validate_policy(
                    value,
                    base.as_deref().into_iter().chain(comparison.values()),
                )
            }
            (
                Self::SelectedAnalysis { value },
                MergeEvidence::SelectedAnalysis {
                    namespace,
                    base,
                    values,
                },
            ) => validate_selection(
                *namespace,
                value.as_deref(),
                std::iter::once(base.as_deref()).chain(values.iter().map(Option::as_ref)),
            ),
            (
                Self::SelectedAnalysis { value },
                MergeEvidence::SelectedAnalysisEvaluation {
                    namespace,
                    base,
                    comparison,
                },
            ) => validate_selection(
                *namespace,
                value.as_deref(),
                std::iter::once(base.as_deref()).chain(comparison.values().map(Option::as_ref)),
            ),
            _ => Err(MergeReviewError::ResolutionKind {
                expected: evidence.subject_kind(),
                found: self.subject_kind(),
            }),
        }
    }
}

fn validate_policy<'a>(
    value: &Policy,
    mut recorded: impl Iterator<Item = &'a Policy>,
) -> Result<(), MergeReviewError> {
    if !recorded.any(|candidate| candidate == value) {
        return Err(MergeReviewError::PolicyValueNotRecorded {
            value: Box::new(value.clone()),
        });
    }
    Ok(())
}

fn validate_selection<'a>(
    namespace: precision_claims::NamespaceId,
    value: Option<&SelectedAnalysis>,
    mut recorded: impl Iterator<Item = Option<&'a SelectedAnalysis>>,
) -> Result<(), MergeReviewError> {
    if let Some(selection) = value
        && selection.namespace != namespace
    {
        return Err(MergeReviewError::SelectionNamespace {
            expected: namespace,
            found: selection.namespace,
        });
    }
    if value.is_some() && !recorded.any(|candidate| candidate == value) {
        return Err(MergeReviewError::SelectionValueNotRecorded {
            namespace,
            value: value.cloned().map(Box::new),
        });
    }
    Ok(())
}
