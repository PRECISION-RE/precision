use crate::{AnalysisRequest, NamespaceId};
use precision_attribution::TrackedAttribution;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Explicit user selection pinned to one complete recipe and scope.
#[derive(
    Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize, WireModel, WireSource,
)]
#[wire_source(error = SelectedAnalysisSourceError, key = namespace)]
#[serde(deny_unknown_fields)]
#[wire(view = SelectedAnalysisView)]
pub struct SelectedAnalysis {
    /// Exact admitted recipe namespace.
    pub namespace: NamespaceId,
    /// Complete reconstructible invocation.
    pub request: AnalysisRequest,
    /// Actual user who selected the configuration.
    pub selected_by: TrackedAttribution,
}

impl SelectedAnalysis {
    /// Whether both records select the same namespace and request, whoever selected them.
    pub(crate) fn same_selection(&self, other: &Self) -> bool {
        self.namespace == other.namespace && self.request == other.request
    }

    /// Order of the attributions that merge to one selection: the derived debug rendering of `selected_by`.
    ///
    /// The rendering is deterministic within one build; a merge of two builds may keep the other attribution.
    pub(crate) fn attribution_key(&self) -> String {
        format!("{:?}", self.selected_by)
    }
}
