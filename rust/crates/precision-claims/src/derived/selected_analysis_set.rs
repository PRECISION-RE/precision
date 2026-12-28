use std::collections::BTreeSet;

use super::{SelectedAnalysis, SelectedAnalysisError};
use crate::{MemberValueMerge, NamespaceId};
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Deterministic selected recipes, with one exact record per namespace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<SelectedAnalysis>")]
pub struct SelectedAnalysisSet(Vec<SelectedAnalysis>);

impl Serialize for SelectedAnalysisSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl WireValue for SelectedAnalysisSet {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl SelectedAnalysisSet {
    /// Ordered recipes; only exact duplicate selections are removed.
    ///
    /// # Errors
    /// Conflicting requests or attribution under one namespace.
    pub fn new(mut selections: Vec<SelectedAnalysis>) -> Result<Self, SelectedAnalysisError> {
        selections.sort_by_key(|selection| selection.namespace);
        for (first, second) in selections.iter().zip(selections.iter().skip(1)) {
            if first.namespace == second.namespace && first != second {
                return Err(SelectedAnalysisError::ConflictingNamespace {
                    namespace: first.namespace,
                });
            }
        }
        selections.dedup();
        Ok(Self(selections))
    }

    /// Complete selected recipes in namespace order.
    #[must_use]
    pub fn selections(&self) -> &[SelectedAnalysis] {
        &self.0
    }

    /// Whether the view selects no derived recipe.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Three-way merge of the selections of two sides against their common ancestor, one namespace at a time.
    ///
    /// A side that left a namespace as the ancestor had it yields to the other side.
    /// A namespace both sides changed differently stays unselected and is returned in namespace order.
    #[must_use]
    pub fn merge(base: &Self, ours: &Self, theirs: &Self) -> (Self, Vec<NamespaceId>) {
        Self::merge_parents(base, ours, &[theirs])
    }

    /// Merges every parent against the namespace ancestor, retaining divergent namespaces as unselected.
    #[must_use]
    pub fn merge_parents(
        base: &Self,
        first: &Self,
        remaining: &[&Self],
    ) -> (Self, Vec<NamespaceId>) {
        let parents: Vec<_> = std::iter::once(first)
            .chain(remaining.iter().copied())
            .collect();
        let namespaces: BTreeSet<NamespaceId> = std::iter::once(base)
            .chain(parents.iter().copied())
            .flat_map(|parent| &parent.0)
            .map(|selection| selection.namespace)
            .collect();
        let mut selections = Vec::new();
        let mut conflicts = Vec::new();
        for namespace in namespaces {
            let base_record = base.record(namespace);
            let sides: Vec<Option<&SelectedAnalysis>> = std::iter::once(first.record(namespace))
                .chain(remaining.iter().map(|parent| parent.record(namespace)))
                .collect();
            let changed: Vec<Option<&SelectedAnalysis>> = sides
                .into_iter()
                .filter(|side| *side != base_record)
                .collect();
            if let Some(chosen) = same_selection_attribution(&changed) {
                selections.push(chosen.clone());
                continue;
            }
            let first_record = first.record(namespace);
            let remaining_records: Vec<_> = remaining
                .iter()
                .map(|parent| parent.record(namespace))
                .collect();
            let remaining_refs: Vec<_> = remaining_records.iter().collect();
            let merged =
                MemberValueMerge::merge(Some(&base_record), &first_record, &remaining_refs, &None);
            if !merged.alternatives().is_empty() {
                conflicts.push(namespace);
            }
            selections.extend(merged.kept().cloned());
        }
        (Self(selections), conflicts)
    }

    fn record(&self, namespace: NamespaceId) -> Option<&SelectedAnalysis> {
        self.0
            .iter()
            .find(|selection| selection.namespace == namespace)
    }
}

/// The attribution kept when every changed side selects the same recipe, and `None` otherwise.
///
/// Two users who selected one recipe merge to one selection. The attribution kept is the one whose
/// serialized form sorts first, so both merge orders keep the same record.
fn same_selection_attribution<'a>(
    changed: &[Option<&'a SelectedAnalysis>],
) -> Option<&'a SelectedAnalysis> {
    let records = changed.iter().copied().collect::<Option<Vec<_>>>()?;
    let (first, others) = records.split_first()?;
    if others.iter().any(|other| !first.same_selection(other)) {
        return None;
    }
    records
        .into_iter()
        .min_by_key(|record| record.attribution_key())
}

impl TryFrom<Vec<SelectedAnalysis>> for SelectedAnalysisSet {
    type Error = SelectedAnalysisError;

    fn try_from(selections: Vec<SelectedAnalysis>) -> Result<Self, Self::Error> {
        Self::new(selections)
    }
}

impl From<SelectedAnalysisSet> for Vec<SelectedAnalysis> {
    fn from(selections: SelectedAnalysisSet) -> Self {
        selections.0
    }
}
