use precision_binary_model::InputIdentity;
use precision_claims::{ClaimId, Element, NamespaceId, Policy, SelectedAnalysis};
use serde::{Deserialize, Serialize};

use super::error::MergeRecordError;
use super::{HistoricalMergeFailure, MergeSubjectKind, MergeValueEvidence, ProjectMergeEvidence};
use crate::codec::canonical_set;
use crate::constants::MIN_CONTESTED_ALTERNATIVES;
use crate::{ClaimState, EntityPath, ProjectFile};

/// Side-free values retained for one contested or historically evaluated merge subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MergeEvidence {
    /// Historical evaluation stopped without a complete semantic result.
    NotEvaluable {
        /// Stable original failure context, without backend message text.
        failure: Box<HistoricalMergeFailure>,
        /// Original named resource refusal, when one prevented evaluation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource: Option<precision_resource_bounds::ResourceBoundError>,
    },
    /// One side removed an existing claim while another changed its status.
    ClaimDeletion {
        /// Entity whose canonical file carries the record.
        element: Element,
        /// Immutable claim identifier.
        claim: ClaimId,
        /// State in the common ancestor.
        base: ClaimState,
        /// Changed state retained by the merge against deletion.
        kept: ClaimState,
    },
    /// Divergent arbitration policies, retaining the symmetric effective policy.
    Policy {
        /// Original common policy, absent for an added manifest.
        base: Option<Box<Policy>>,
        /// Effective base policy, or the new-project default without a base.
        kept: Box<Policy>,
        /// All distinct divergent policies in canonical order.
        values: Vec<Policy>,
    },
    /// Divergent explicit recipe selections for one namespace.
    SelectedAnalysis {
        /// Namespace shared by all retained selections.
        namespace: NamespaceId,
        /// Original selection, absent when the namespace was unselected.
        base: Option<Box<SelectedAnalysis>>,
        /// Every divergent selection, with absence represented explicitly.
        values: Vec<Option<SelectedAnalysis>>,
    },
    /// Historical comparison of one immutable claim, retaining committed deletion as a real state.
    ClaimEvaluation {
        /// Entity whose canonical file carries the finding.
        element: Element,
        /// Immutable claim identifier.
        claim: ClaimId,
        /// State in the evaluated ancestor.
        base: ClaimState,
        /// Parsed historical values and exact-record admission facts.
        comparison: Box<MergeValueEvidence<ClaimState>>,
    },
    /// Historical policy comparison, separate from driver-contested effective policy.
    PolicyEvaluation {
        /// Original policy, absent without an ancestor manifest.
        base: Option<Box<Policy>>,
        /// Parsed historical policies and exact-record admission facts.
        comparison: Box<MergeValueEvidence<Policy>>,
    },
    /// Historical optional recipe selection in one namespace.
    SelectedAnalysisEvaluation {
        /// Namespace of every recorded selection.
        namespace: NamespaceId,
        /// Original selection, absent when unselected.
        base: Option<Box<SelectedAnalysis>>,
        /// Explicit optional values and exact-record admission facts.
        comparison: Box<MergeValueEvidence<Option<SelectedAnalysis>>>,
    },
    /// Historical membership comparison of one exact binary input.
    InputEvaluation {
        /// Binary identity whose membership was compared.
        input: InputIdentity,
        /// Membership in the ancestor manifest.
        base: bool,
        /// Actual parent, recomputed and committed membership.
        comparison: Box<MergeValueEvidence<bool>>,
    },
    /// One project-level finding when the committed scoped tree equals a parent's tree.
    ProjectEvaluation {
        /// Scoped tree equality and complete historical leaf evidence.
        comparison: Box<ProjectMergeEvidence>,
    },
}

impl MergeEvidence {
    /// Semantic subject whose values the evidence retains.
    #[must_use]
    pub const fn subject_kind(&self) -> MergeSubjectKind {
        match self {
            Self::ClaimDeletion { .. } | Self::ClaimEvaluation { .. } => MergeSubjectKind::Claim,
            Self::Policy { .. } | Self::PolicyEvaluation { .. } => MergeSubjectKind::Policy,
            Self::SelectedAnalysis { .. } | Self::SelectedAnalysisEvaluation { .. } => {
                MergeSubjectKind::SelectedAnalysis
            }
            Self::InputEvaluation { .. } => MergeSubjectKind::Input,
            Self::ProjectEvaluation { .. } | Self::NotEvaluable { .. } => MergeSubjectKind::Project,
        }
    }

    /// Entity subject, absent for a manifest member.
    #[must_use]
    pub const fn element(&self) -> Option<Element> {
        match self {
            Self::ClaimDeletion { element, .. } | Self::ClaimEvaluation { element, .. } => {
                Some(*element)
            }
            Self::Policy { .. }
            | Self::SelectedAnalysis { .. }
            | Self::PolicyEvaluation { .. }
            | Self::SelectedAnalysisEvaluation { .. }
            | Self::InputEvaluation { .. }
            | Self::ProjectEvaluation { .. }
            | Self::NotEvaluable { .. } => None,
        }
    }

    /// Canonical project-relative path of this subject's carrier.
    #[must_use]
    pub fn path(&self) -> String {
        self.element()
            .map_or_else(ProjectFile::manifest_path, |element| {
                EntityPath::for_element(element).relative_path()
            })
    }

    /// Whether this evidence was produced by historical evaluation rather than the merge driver.
    #[must_use]
    pub const fn is_evaluation(&self) -> bool {
        matches!(
            self,
            Self::ClaimEvaluation { .. }
                | Self::PolicyEvaluation { .. }
                | Self::SelectedAnalysisEvaluation { .. }
                | Self::InputEvaluation { .. }
                | Self::ProjectEvaluation { .. }
                | Self::NotEvaluable { .. }
        )
    }

    pub(super) fn evaluation_parent_value_count(&self) -> Option<usize> {
        match self {
            Self::ClaimEvaluation { comparison, .. } => Some(comparison.parents().len()),
            Self::PolicyEvaluation { comparison, .. } => Some(comparison.parents().len()),
            Self::SelectedAnalysisEvaluation { comparison, .. } => Some(comparison.parents().len()),
            Self::InputEvaluation { comparison, .. } => Some(comparison.parents().len()),
            Self::ProjectEvaluation { comparison } => Some(comparison.parent_value_count()),
            Self::NotEvaluable { .. } => Some(0),
            Self::ClaimDeletion { .. } | Self::Policy { .. } | Self::SelectedAnalysis { .. } => {
                None
            }
        }
    }

    pub(crate) fn require_evaluation_leaf(&self) -> Result<(), MergeRecordError> {
        if matches!(self, Self::NotEvaluable { .. }) {
            return Err(MergeRecordError::ProjectEvaluationNotEvaluable);
        }
        if matches!(self, Self::ProjectEvaluation { .. }) {
            return Err(MergeRecordError::ProjectEvaluationNested);
        }
        if !self.is_evaluation() {
            return Err(MergeRecordError::ProjectEvaluationDriverSubject {
                subject: self.subject_kind(),
            });
        }
        Ok(())
    }

    pub(super) fn normalized(self) -> Result<Self, MergeRecordError> {
        match self {
            Self::NotEvaluable { failure, resource } => {
                Self::normalize_not_evaluable(*failure, resource)
            }
            Self::ProjectEvaluation { comparison } => Ok(Self::ProjectEvaluation {
                comparison: Box::new(comparison.normalized()?),
            }),
            Self::ClaimDeletion {
                base: ClaimState::Absent,
                ..
            } => Err(MergeRecordError::ClaimBaseAbsent),
            Self::ClaimDeletion {
                kept: ClaimState::Absent,
                ..
            } => Err(MergeRecordError::ClaimKeptAbsent),
            Self::ClaimDeletion { base, kept, .. } if base == kept => {
                Err(MergeRecordError::ClaimUnchanged { state: base })
            }
            record @ Self::ClaimDeletion { .. } => Ok(record),
            Self::Policy { base, kept, values } => Self::normalize_policy(base, kept, values),
            Self::SelectedAnalysis {
                namespace,
                base,
                values,
            } => {
                check_selection_namespace(
                    namespace,
                    base.as_deref().into_iter().chain(values.iter().flatten()),
                )?;
                let values = canonical_set(values)?;
                if values.len() < MIN_CONTESTED_ALTERNATIVES {
                    return Err(MergeRecordError::SelectionAlternatives {
                        count: values.len(),
                    });
                }
                Ok(Self::SelectedAnalysis {
                    namespace,
                    base,
                    values,
                })
            }
            Self::ClaimEvaluation {
                element,
                claim,
                base,
                comparison,
            } => Ok(Self::ClaimEvaluation {
                element,
                claim,
                base,
                comparison: Box::new(comparison.normalized()?),
            }),
            Self::PolicyEvaluation { base, comparison } => Ok(Self::PolicyEvaluation {
                base,
                comparison: Box::new(comparison.normalized()?),
            }),
            Self::SelectedAnalysisEvaluation {
                namespace,
                base,
                comparison,
            } => {
                check_selection_namespace(
                    namespace,
                    base.as_deref()
                        .into_iter()
                        .chain(comparison.values().flatten()),
                )?;
                Ok(Self::SelectedAnalysisEvaluation {
                    namespace,
                    base,
                    comparison: Box::new(comparison.normalized()?),
                })
            }
            Self::InputEvaluation {
                input,
                base,
                comparison,
            } => {
                if comparison.recomputed_record().is_some() {
                    return Err(MergeRecordError::InputEvaluationContested);
                }
                Ok(Self::InputEvaluation {
                    input,
                    base,
                    comparison: Box::new(comparison.normalized()?),
                })
            }
        }
    }

    fn normalize_not_evaluable(
        failure: HistoricalMergeFailure,
        resource: Option<precision_resource_bounds::ResourceBoundError>,
    ) -> Result<Self, MergeRecordError> {
        if let Some(resource) = resource
            && !resource.proves_refusal()
        {
            return Err(MergeRecordError::NotEvaluableResource { resource });
        }
        Ok(Self::NotEvaluable {
            failure: Box::new(failure.normalized()?),
            resource,
        })
    }

    fn normalize_policy(
        base: Option<Box<Policy>>,
        kept: Box<Policy>,
        values: Vec<Policy>,
    ) -> Result<Self, MergeRecordError> {
        let values = canonical_set(values)?;
        if values.len() < MIN_CONTESTED_ALTERNATIVES {
            return Err(MergeRecordError::PolicyAlternatives {
                count: values.len(),
            });
        }
        let expected = base.as_deref().cloned().unwrap_or_default();
        if *kept != expected {
            return Err(MergeRecordError::PolicyKeptValue {
                expected: Box::new(expected),
                kept,
            });
        }
        Ok(Self::Policy { base, kept, values })
    }
}

fn check_selection_namespace<'a>(
    namespace: NamespaceId,
    selections: impl IntoIterator<Item = &'a SelectedAnalysis>,
) -> Result<(), MergeRecordError> {
    for selection in selections {
        if selection.namespace != namespace {
            return Err(MergeRecordError::SelectionNamespace {
                expected: namespace,
                found: selection.namespace,
            });
        }
    }
    Ok(())
}
