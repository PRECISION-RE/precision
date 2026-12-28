use precision_claims::NamespaceId;

use precision_resource_bounds::ResourceBounds;

use super::NamespacePlanningFacts;
use super::retention_measure::exceeded_measure;

/// Which item parts a catalogue read decodes for one namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PartPlan {
    /// Claim rows.
    pub(crate) claims: bool,
    /// Read observation rows.
    pub(crate) reads: bool,
    /// Reference, return read, return query and refusal rows.
    pub(crate) qualification: bool,
}

impl PartPlan {
    /// No part of the namespace.
    pub(crate) const NONE: Self = Self {
        claims: false,
        reads: false,
        qualification: false,
    };

    /// Every part of the namespace.
    pub(crate) const ALL: Self = Self {
        claims: true,
        reads: true,
        qualification: true,
    };
}

/// Chooses item parts from fixed retention and observed-eligibility facts.
pub(crate) type PlanParts<'plan> = dyn Fn(NamespaceId, &NamespacePlanningFacts) -> PartPlan + 'plan;

/// Loads all parts of fitting confirmation targets and the canonical parts of other namespaces.
/// A target exceeding either retention bound loads no item part.
pub(crate) fn confirmed_parts<'plan>(
    manifest: &'plan precision_project_format::ProjectManifest,
    confirmed: &'plan [NamespaceId],
    bounds: &'plan ResourceBounds,
) -> impl Fn(NamespaceId, &NamespacePlanningFacts) -> PartPlan + 'plan {
    let canonical = canonical_parts(manifest, None, bounds);
    move |namespace, facts| {
        if confirmed.contains(&namespace) {
            if exceeded_measure(facts.retention, bounds).is_some() {
                PartPlan::NONE
            } else {
                PartPlan::ALL
            }
        } else {
            canonical(namespace, facts)
        }
    }
}

/// Selects no item row of any namespace.
pub(crate) fn header_only_parts() -> impl Fn(NamespaceId, &NamespacePlanningFacts) -> PartPlan {
    |_: NamespaceId, _: &NamespacePlanningFacts| PartPlan::NONE
}

/// Loads selected claims and selected or current reads.
/// A fitting explicit target loads every part; a held target loads none.
pub(crate) fn canonical_parts<'a>(
    manifest: &'a precision_project_format::ProjectManifest,
    target: Option<NamespaceId>,
    bounds: &'a ResourceBounds,
) -> impl Fn(NamespaceId, &NamespacePlanningFacts) -> PartPlan + 'a {
    let selected: std::collections::BTreeSet<NamespaceId> = manifest
        .selected_analysis()
        .iter()
        .map(|selection| selection.namespace)
        .collect();
    move |namespace, facts| {
        if exceeded_measure(facts.retention, bounds).is_some() {
            return PartPlan::NONE;
        }
        if Some(namespace) == target {
            return PartPlan::ALL;
        }
        let selected = selected.contains(&namespace);
        PartPlan {
            claims: selected,
            reads: selected || facts.current,
            qualification: false,
        }
    }
}

#[cfg(test)]
mod tests;
