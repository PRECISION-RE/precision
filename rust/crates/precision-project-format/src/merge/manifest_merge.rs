use std::collections::BTreeSet;

use precision_binary_model::InputIdentity;
use precision_claims::{MemberValueMerge, NamespaceId, Policy, SelectedAnalysisSet};
use precision_resource_bounds::ResourceBounds;

use super::manifest_conflict::ManifestConflict;
use crate::manifest::ProjectManifest;
use crate::{
    ManifestError, ManifestMergeRecords, MergeError, MergeEvidence, MergeRecord,
    MergeRecordSetMerge,
};

/// Result of the three-way merge of the versions of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestMerge {
    merged: ProjectManifest,
    conflicts: Vec<ManifestConflict>,
    records: MergeRecordSetMerge,
}

impl ManifestMerge {
    /// Merges `ours` and `theirs` against their common ancestor `base`, `None` when there is none.
    ///
    /// An input stays when both sides keep it or one side adds it; the newer format wins.
    /// An unchanged policy yields to the other side's policy.
    /// Divergent policies retain the ancestor policy, or the default without an ancestor.
    /// Divergent selections remain unselected within their namespace.
    /// Side-free records retain every divergent value within the configured output bounds.
    ///
    /// # Errors
    /// Evidence, provenance and complete output resource refusals remain typed.
    pub fn merge(
        base: Option<&ProjectManifest>,
        ours: &ProjectManifest,
        theirs: &ProjectManifest,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        Self::merge_parents(base, ours, &[theirs], bounds)
    }

    /// Merges all real parents against one ancestor without an order-based member winner.
    /// Divergent policies retain the ancestor or default; divergent selections remain unselected.
    /// Evidence retains every distinct change and complete output satisfies the configured bounds.
    ///
    /// # Errors
    /// Evidence, provenance and complete output resource refusals remain typed.
    pub fn merge_parents(
        base: Option<&ProjectManifest>,
        first: &ProjectManifest,
        remaining: &[&ProjectManifest],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let parents: Vec<_> = std::iter::once(first)
            .chain(remaining.iter().copied())
            .collect();
        let inputs = merged_inputs(base, &parents);
        let mut conflicts = Vec::new();
        let mut generated = Vec::new();
        let default_policy = Policy::default();
        let kept = base.map_or(&default_policy, ProjectManifest::policy);
        let remaining_policies: Vec<_> = remaining.iter().map(|parent| parent.policy()).collect();
        let policy = MemberValueMerge::merge(
            base.map(ProjectManifest::policy),
            first.policy(),
            &remaining_policies,
            kept,
        );
        if !policy.alternatives().is_empty() {
            conflicts.push(ManifestConflict::Policy);
            generated.push(
                MergeRecord::builder()
                    .merge(MergeEvidence::Policy {
                        base: base.map(|manifest| Box::new(manifest.policy().clone())),
                        kept: Box::new(policy.kept().clone()),
                        values: policy.alternatives().to_vec(),
                    })
                    .bounds(bounds)
                    .build()?,
            );
        }
        let no_selection = SelectedAnalysisSet::default();
        let remaining_selections: Vec<_> = remaining
            .iter()
            .map(|parent| parent.selected_analysis_set())
            .collect();
        let (selected_analysis, selection_conflicts) = SelectedAnalysisSet::merge_parents(
            base.map_or(&no_selection, ProjectManifest::selected_analysis_set),
            first.selected_analysis_set(),
            &remaining_selections,
        );
        for namespace in selection_conflicts {
            generated.push(selection_record(namespace, base, first, remaining, bounds)?);
            conflicts.push(ManifestConflict::SelectedAnalysis { namespace });
        }
        let remaining_records: Vec<_> = remaining
            .iter()
            .map(|parent| parent.merge_records().records())
            .collect();
        let records = MergeRecordSetMerge::merge_parents(
            base.map_or(&[], |manifest| manifest.merge_records().records()),
            first.merge_records().records(),
            &remaining_records,
            generated,
            bounds,
        )?;
        let merge_records = ManifestMergeRecords::new(records.records().cloned().collect())
            .map_err(|source| MergeError::WriteManifest(ManifestError::from(source)))?;
        let format = remaining
            .iter()
            .fold(first.format(), |format, parent| format.max(parent.format()))
            .clone();
        let merged = ProjectManifest::builder()
            .format(format)
            .inputs(inputs)
            .policy(policy.kept().clone())
            .selected_analysis(selected_analysis)
            .merge_records(merge_records)
            .build();
        merged
            .to_bytes_bounded(bounds)
            .map_err(MergeError::WriteManifest)?;
        Ok(Self {
            merged,
            conflicts,
            records,
        })
    }

    /// The merged manifest.
    #[must_use]
    pub const fn merged(&self) -> &ProjectManifest {
        &self.merged
    }

    pub(in crate::merge) fn into_merged(self) -> ProjectManifest {
        self.merged
    }

    /// Members with distinct changes across the real parents.
    #[must_use]
    pub fn conflicts(&self) -> &[ManifestConflict] {
        &self.conflicts
    }

    /// Persisted fresh and carried evidence for contested manifest members.
    #[must_use]
    pub const fn records(&self) -> &MergeRecordSetMerge {
        &self.records
    }
}

fn selection_record(
    namespace: NamespaceId,
    base: Option<&ProjectManifest>,
    first: &ProjectManifest,
    remaining: &[&ProjectManifest],
    bounds: &ResourceBounds,
) -> Result<MergeRecord, MergeError> {
    let selection = |manifest: &ProjectManifest| {
        manifest
            .selected_analysis()
            .iter()
            .find(|selection| selection.namespace == namespace)
            .cloned()
    };
    let base_selection = base.and_then(selection);
    let first_selection = selection(first);
    let remaining_values: Vec<_> = remaining.iter().map(|parent| selection(parent)).collect();
    let remaining_refs: Vec<_> = remaining_values.iter().collect();
    let merged_selection = MemberValueMerge::merge(
        Some(&base_selection),
        &first_selection,
        &remaining_refs,
        &None,
    );
    Ok(MergeRecord::builder()
        .merge(MergeEvidence::SelectedAnalysis {
            namespace,
            base: base_selection.map(Box::new),
            values: merged_selection.alternatives().to_vec(),
        })
        .bounds(bounds)
        .build()?)
}

fn merged_inputs(
    base: Option<&ProjectManifest>,
    parents: &[&ProjectManifest],
) -> Vec<InputIdentity> {
    let base_inputs: BTreeSet<_> = base.into_iter().flat_map(ProjectManifest::inputs).collect();
    let parent_inputs: Vec<BTreeSet<_>> = parents
        .iter()
        .map(|parent| parent.inputs().iter().collect())
        .collect();
    let all_inputs: BTreeSet<_> = parent_inputs
        .iter()
        .flat_map(|inputs| inputs.iter().copied())
        .collect();
    all_inputs
        .into_iter()
        .filter(|input| {
            !base_inputs.contains(*input)
                || parent_inputs.iter().all(|inputs| inputs.contains(*input))
        })
        .copied()
        .collect()
}
