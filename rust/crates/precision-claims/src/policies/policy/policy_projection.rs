use super::super::default_rankings;
use super::Policy;
use crate::policies::{KindPolicy, PolicyOverride, SourceActivationOverride};

/// Borrowed policy members in canonical record and identity form.
#[derive(Debug, precision_wire_model_derive::WireModel)]
#[wire(view = PolicyProjectionView)]
pub(super) struct PolicyProjection<'a> {
    names: &'a KindPolicy,
    comments: &'a KindPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    no_return: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    function_boundaries: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    call_targets: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cross_references: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    switch_layout: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    switch_targets: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    calling_convention: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_type: Option<&'a KindPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prototype: Option<&'a KindPolicy>,
    overrides: &'a Vec<PolicyOverride>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_overrides: Option<&'a Vec<SourceActivationOverride>>,
}

impl<'a> PolicyProjection<'a> {
    pub(super) fn of(policy: &'a Policy) -> Self {
        Self {
            names: &policy.names,
            comments: &policy.comments,
            no_return: (!default_rankings::is_default_no_return_policy(&policy.no_return))
                .then_some(&policy.no_return),
            function_boundaries: (!default_rankings::is_default_boundary_policy(
                &policy.function_boundaries,
            ))
            .then_some(&policy.function_boundaries),
            call_targets: (!default_rankings::is_default_call_target_policy(&policy.call_targets))
                .then_some(&policy.call_targets),
            cross_references: (!default_rankings::is_default_reference_policy(
                &policy.cross_references,
            ))
            .then_some(&policy.cross_references),
            switch_layout: (!default_rankings::is_default_switch_layout_policy(
                &policy.switch_layout,
            ))
            .then_some(&policy.switch_layout),
            switch_targets: (!default_rankings::is_default_switch_target_policy(
                &policy.switch_targets,
            ))
            .then_some(&policy.switch_targets),
            calling_convention: (!default_rankings::is_default_convention_policy(
                &policy.calling_convention,
            ))
            .then_some(&policy.calling_convention),
            data_type: (!default_rankings::is_default_data_type_policy(&policy.data_type))
                .then_some(&policy.data_type),
            prototype: (!default_rankings::is_default_prototype_policy(&policy.prototype))
                .then_some(&policy.prototype),
            overrides: &policy.overrides,
            source_overrides: (!policy.source_overrides.is_empty())
                .then_some(&policy.source_overrides),
        }
    }
}
