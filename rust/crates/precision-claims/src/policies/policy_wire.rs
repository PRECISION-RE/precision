use serde::Deserialize;

use super::kind_policy::KindPolicy;
use super::policy_override::PolicyOverride;
use super::source::SourceActivationOverride;

/// Fields of a policy as stored, before the combiners are checked against their kinds.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PolicyWire {
    pub(super) names: KindPolicy,
    pub(super) comments: KindPolicy,
    #[serde(default = "super::default_rankings::default_no_return_policy")]
    pub(super) no_return: KindPolicy,
    #[serde(default = "super::default_rankings::default_boundary_policy")]
    pub(super) function_boundaries: KindPolicy,
    #[serde(default = "super::default_rankings::default_call_target_policy")]
    pub(super) call_targets: KindPolicy,
    #[serde(default = "super::default_rankings::default_reference_policy")]
    pub(super) cross_references: KindPolicy,
    #[serde(default = "super::default_rankings::default_switch_layout_policy")]
    pub(super) switch_layout: KindPolicy,
    #[serde(default = "super::default_rankings::default_switch_target_policy")]
    pub(super) switch_targets: KindPolicy,
    #[serde(default = "super::default_rankings::default_convention_policy")]
    pub(super) calling_convention: KindPolicy,
    #[serde(default = "super::default_rankings::default_data_type_policy")]
    pub(super) data_type: KindPolicy,
    #[serde(default = "super::default_rankings::default_prototype_policy")]
    pub(super) prototype: KindPolicy,
    #[serde(default)]
    pub(super) overrides: Vec<PolicyOverride>,
    #[serde(default)]
    pub(super) source_overrides: Vec<SourceActivationOverride>,
}
