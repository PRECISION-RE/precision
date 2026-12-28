use std::collections::{BTreeMap, BTreeSet};

use precision_claims::{NamespaceId, SelectedAnalysis};
use precision_resource_bounds::ResourceBounds;

use super::{InputMergeEvaluation, PolicyMergeEvaluation, SelectionMergeEvaluation};
use crate::merge::evaluation::comparison::{MergeEvaluationRecords, MergeValueEvaluation};
use crate::merge::evaluation::evidence::evaluated_records;
use crate::merge::file::{MergeVersionReader, MergeVersions};
use crate::{
    ManifestMerge, MergeError, MergeEvidence, MergeProvenance, MergeRecord, MergeSide,
    ProjectManifest,
};

/// Pure policy, recipe-selection and input-membership evaluation of a committed manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestMergeEvaluation {
    recomputed: ProjectManifest,
    policy: PolicyMergeEvaluation,
    selections: Vec<SelectionMergeEvaluation>,
    inputs: Vec<InputMergeEvaluation>,
}

impl ManifestMergeEvaluation {
    /// Canonical persistent findings for policy, recipe selections and input membership.
    ///
    /// Clean and exactly deferred comparisons produce no finding.
    ///
    /// # Errors
    ///
    /// Invalid evaluation/provenance, complete finding count and record-size refusals remain typed.
    pub fn findings(
        &self,
        provenance: &MergeProvenance,
        bounds: &ResourceBounds,
    ) -> Result<Vec<MergeRecord>, MergeError> {
        let policy = self
            .policy
            .comparison()
            .finding_evidence()
            .map(|comparison| {
                (
                    MergeEvidence::PolicyEvaluation {
                        base: self.policy.base().cloned().map(Box::new),
                        comparison: Box::new(comparison),
                    },
                    self.policy.comparison().parents().len(),
                )
            });
        let selections = self.selections.iter().filter_map(|subject| {
            subject.comparison().finding_evidence().map(|comparison| {
                (
                    MergeEvidence::SelectedAnalysisEvaluation {
                        namespace: subject.namespace(),
                        base: subject.base().cloned().map(Box::new),
                        comparison: Box::new(comparison),
                    },
                    subject.comparison().parents().len(),
                )
            })
        });
        let inputs = self.inputs.iter().filter_map(|subject| {
            subject.comparison().finding_evidence().map(|comparison| {
                (
                    MergeEvidence::InputEvaluation {
                        input: subject.input(),
                        base: subject.base(),
                        comparison: Box::new(comparison),
                    },
                    subject.comparison().parents().len(),
                )
            })
        });
        evaluated_records(
            policy.into_iter().chain(selections).chain(inputs),
            provenance,
            bounds,
        )
    }

    /// Parses bounded historical manifests and evaluates every semantic member against committed bytes.
    ///
    /// Empty ancestor bytes represent absence; actual parent and committed manifests must be readable.
    /// Actual parents retain their zero-based input positions in refusal diagnostics.
    ///
    /// # Errors
    ///
    /// Refused ancestor, parent or committed input retains its labelled typed cause.
    /// Canonical evidence failures and complete recomputed-output bounds remain typed.
    pub fn evaluate_bytes(
        base: &[u8],
        first: &[u8],
        remaining: &[&[u8]],
        committed: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let versions = MergeVersions::parents(base, first, remaining);
        let reader = MergeVersionReader::new(bounds);
        let base = reader.manifest_base(versions.base())?;
        let (first, remaining) =
            versions.read_parents(|side, bytes| reader.manifest(side, bytes))?;
        let committed = reader.manifest(MergeSide::Committed, committed)?;
        let remaining: Vec<_> = remaining.iter().collect();
        Self::evaluate(base.as_ref(), &first, &remaining, &committed, bounds)
    }

    /// Recomputes every actual parent and compares parsed semantic members independently.
    ///
    /// Exact generated evidence and unchanged kept values are both required for deferral.
    /// Missing selections remain explicit, and committed-only namespaces and inputs are included.
    ///
    /// # Errors
    ///
    /// Canonical evidence failures and complete merged-output bounds retain their original typed causes.
    pub fn evaluate(
        base: Option<&ProjectManifest>,
        first: &ProjectManifest,
        remaining: &[&ProjectManifest],
        committed: &ProjectManifest,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let merged = ManifestMerge::merge_parents(base, first, remaining, bounds)?;
        let records =
            MergeEvaluationRecords::new(merged.records(), committed.merge_records().records())?;
        let mut expected_policy = None;
        let mut expected_selections = BTreeMap::new();
        for (identity, evidence) in records.generated() {
            match evidence {
                MergeEvidence::Policy { .. } => expected_policy = Some(identity),
                MergeEvidence::SelectedAnalysis { namespace, .. } => {
                    expected_selections.insert(*namespace, identity);
                }
                MergeEvidence::ClaimDeletion { .. }
                | MergeEvidence::ClaimEvaluation { .. }
                | MergeEvidence::PolicyEvaluation { .. }
                | MergeEvidence::SelectedAnalysisEvaluation { .. }
                | MergeEvidence::InputEvaluation { .. }
                | MergeEvidence::ProjectEvaluation { .. }
                | MergeEvidence::NotEvaluable { .. } => {}
            }
        }
        let parents: Vec<_> = std::iter::once(first)
            .chain(remaining.iter().copied())
            .collect();
        let policy = PolicyMergeEvaluation::new(
            base.map(|manifest| manifest.policy().clone()),
            MergeValueEvaluation::new(
                parents
                    .iter()
                    .map(|parent| parent.policy().clone())
                    .collect(),
                merged.merged().policy().clone(),
                committed.policy().clone(),
                expected_policy,
                &records,
            ),
        );
        let manifests: Vec<_> = base
            .into_iter()
            .chain(parents.iter().copied())
            .chain(std::iter::once(committed))
            .collect();
        let namespaces: BTreeSet<_> = manifests
            .iter()
            .flat_map(|manifest| {
                manifest
                    .selected_analysis()
                    .iter()
                    .map(|selection| selection.namespace)
            })
            .collect();
        let selections = namespaces
            .into_iter()
            .map(|namespace| {
                SelectionMergeEvaluation::new(
                    namespace,
                    base.and_then(|manifest| selection(manifest, namespace)),
                    MergeValueEvaluation::new(
                        parents
                            .iter()
                            .map(|parent| selection(parent, namespace))
                            .collect(),
                        selection(merged.merged(), namespace),
                        selection(committed, namespace),
                        expected_selections.get(&namespace).copied(),
                        &records,
                    ),
                )
            })
            .collect();
        let input_ids: BTreeSet<_> = manifests
            .iter()
            .flat_map(|manifest| manifest.inputs().iter().copied())
            .collect();
        let inputs = input_ids
            .into_iter()
            .map(|input| {
                InputMergeEvaluation::new(
                    input,
                    base.is_some_and(|manifest| manifest.inputs().contains(&input)),
                    MergeValueEvaluation::new(
                        parents
                            .iter()
                            .map(|parent| parent.inputs().contains(&input))
                            .collect(),
                        merged.merged().inputs().contains(&input),
                        committed.inputs().contains(&input),
                        None,
                        &records,
                    ),
                )
            })
            .collect();
        Ok(Self {
            recomputed: merged.into_merged(),
            policy,
            selections,
            inputs,
        })
    }

    /// Complete canonical result from the shared all-parent manifest owner.
    #[must_use]
    pub const fn recomputed(&self) -> &ProjectManifest {
        &self.recomputed
    }
    /// Parsed policy comparison, including a genuinely absent ancestor policy.
    #[must_use]
    pub const fn policy(&self) -> &PolicyMergeEvaluation {
        &self.policy
    }
    /// Every compared selection namespace, sorted by namespace identity.
    #[must_use]
    pub fn selections(&self) -> &[SelectionMergeEvaluation] {
        &self.selections
    }
    /// Every compared binary input, sorted by exact input identity.
    #[must_use]
    pub fn inputs(&self) -> &[InputMergeEvaluation] {
        &self.inputs
    }
}

fn selection(manifest: &ProjectManifest, namespace: NamespaceId) -> Option<SelectedAnalysis> {
    manifest
        .selected_analysis()
        .iter()
        .find(|selection| selection.namespace == namespace)
        .cloned()
}
