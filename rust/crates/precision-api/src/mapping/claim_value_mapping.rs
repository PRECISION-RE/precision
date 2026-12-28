use precision_binary_model::StageAddress;
use precision_claims::{
    FactValue, FunctionBody, NameRole, ReturnBehavior, SetAssertion, SetExtent,
    SwitchEntryEncoding, SwitchLayout,
};
use precision_contract::precision::annotation::v1 as wire;

use super::{
    abi_mapping::AbiMapping, fact_metadata_mapping::FactMetadataMapping,
    stage_mapping::StageMapping, type_mapping::TypeMapping,
};

/// Exhaustive typed projection of retained fact assertions.
pub(super) struct ClaimValueMapping;

impl ClaimValueMapping {
    pub(super) fn value(value: &FactValue) -> wire::ClaimValue {
        use wire::claim_value::Value;

        let value = match value {
            FactValue::DataType { assertion } => Value::from(TypeMapping::data(assertion)),
            FactValue::Prototype { assertion } => Value::from(TypeMapping::prototype(assertion)),
            FactValue::CallingConvention { assertion } => {
                Value::from(AbiMapping::assertion(assertion))
            }
            FactValue::SwitchLayout { layout } => Self::layout(layout),
            FactValue::SwitchTargets { targets } => {
                Value::SwitchTargets(Box::new(Self::targets(targets)))
            }
            FactValue::CallTargets { targets } => {
                Value::CallTargets(Box::new(Self::targets(targets)))
            }
            FactValue::CrossReferences { assertion } => Value::from(wire::ReferenceAssertion {
                kind: FactMetadataMapping::reference_kind(assertion.reference().kind()).into(),
                target: StageMapping::address(assertion.reference().target()).into(),
                membership: FactMetadataMapping::membership(assertion.membership()).into(),
                ..wire::ReferenceAssertion::default()
            }),
            FactValue::Name { name, role } => Value::from(wire::NameAssertion {
                name: name.as_str().to_owned(),
                role: match role {
                    NameRole::Primary => wire::NameRole::NAME_ROLE_PRIMARY,
                    NameRole::Alias => wire::NameRole::NAME_ROLE_ALIAS,
                }
                .into(),
                ..wire::NameAssertion::default()
            }),
            FactValue::Comment { text } => Value::Comment(text.as_str().to_owned()),
            FactValue::FunctionBoundaries { body } => Self::body(body),
            FactValue::NoReturn { behavior } => Self::behavior(*behavior),
        };
        Self::wrap(value)
    }

    pub(super) fn wrap(value: wire::claim_value::Value) -> wire::ClaimValue {
        wire::ClaimValue {
            value: Some(value),
            ..wire::ClaimValue::default()
        }
    }

    pub(super) fn layout(layout: &SwitchLayout) -> wire::claim_value::Value {
        let encoding = match layout.encoding() {
            SwitchEntryEncoding::Absolute {} => {
                wire::switch_layout_assertion::Encoding::Absolute(true)
            }
            SwitchEntryEncoding::Relative { base } => {
                wire::switch_layout_assertion::Encoding::from(StageMapping::address(base))
            }
        };
        wire::claim_value::Value::from(wire::SwitchLayoutAssertion {
            storage: StageMapping::range(layout.storage()).into(),
            entry_size: layout.entry_size().get(),
            encoding: Some(encoding),
            ..wire::SwitchLayoutAssertion::default()
        })
    }

    pub(super) fn body(body: &FunctionBody) -> wire::claim_value::Value {
        wire::claim_value::Value::from(wire::FunctionBodyAssertion {
            ranges: body.ranges().copied().map(StageMapping::range).collect(),
            ..wire::FunctionBodyAssertion::default()
        })
    }

    pub(super) fn behavior(behavior: ReturnBehavior) -> wire::claim_value::Value {
        wire::claim_value::Value::NoReturn(
            match behavior {
                ReturnBehavior::Returns => wire::ReturnBehavior::RETURN_BEHAVIOR_RETURNS,
                ReturnBehavior::DoesNotReturn => {
                    wire::ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN
                }
            }
            .into(),
        )
    }

    fn targets(targets: &SetAssertion<StageAddress>) -> wire::TargetSetAssertion {
        wire::TargetSetAssertion {
            members: targets
                .members()
                .iter()
                .copied()
                .map(StageMapping::address)
                .collect(),
            extent: match targets.extent() {
                SetExtent::Open => wire::SetExtent::SET_EXTENT_OPEN,
                SetExtent::Closed => wire::SetExtent::SET_EXTENT_CLOSED,
            }
            .into(),
            ..wire::TargetSetAssertion::default()
        }
    }
}
