//! Staged assertions spanning every fact family.
use crate::common::{comment, primary};
use precision_binary_model::{FileOffset, ImageStage, StageAddress, StageRange, VirtualAddress};
use precision_claims::{
    CrossReference, CrossReferenceKind, FactValue, FunctionBody, Membership, ReferenceAssertion,
    ReturnBehavior, SetAssertion, SetExtent,
};

fn address(stage: ImageStage, position: u64) -> StageAddress {
    match stage {
        ImageStage::FileImage => StageAddress::FileImage(FileOffset::new(position)),
        ImageStage::RuntimeImage => StageAddress::RuntimeImage(VirtualAddress::new(position)),
    }
}

fn body(stage: ImageStage, length: u64) -> FactValue {
    FactValue::FunctionBoundaries {
        body: FunctionBody::new(vec![
            StageRange::new(address(stage, 0x1000), length).unwrap(),
        ])
        .unwrap(),
    }
}

fn reference(stage: ImageStage, membership: Membership) -> FactValue {
    FactValue::CrossReferences {
        assertion: ReferenceAssertion::builder()
            .reference(
                CrossReference::builder()
                    .target(address(stage, 0x2000))
                    .kind(CrossReferenceKind::Data)
                    .build(),
            )
            .membership(membership)
            .build(),
    }
}

fn switch_layout(stage: ImageStage, length: u64) -> FactValue {
    FactValue::SwitchLayout {
        layout: precision_claims::SwitchLayout::builder()
            .storage(StageRange::new(address(stage, 0x2000), length).unwrap())
            .entry_size(precision_binary_model::ByteCount::new(4))
            .encoding(precision_claims::SwitchEntryEncoding::Absolute {})
            .build()
            .unwrap(),
    }
}
fn switch_targets(stage: ImageStage, position: u64) -> FactValue {
    FactValue::SwitchTargets {
        targets: SetAssertion::builder()
            .members(std::collections::BTreeSet::from([address(stage, position)]))
            .extent(SetExtent::Open)
            .build(),
    }
}

pub(crate) fn assertions(stage: ImageStage) -> [(FactValue, FactValue); 11] {
    [
        (primary("applicable"), primary("foreign")),
        (
            FactValue::DataType {
                assertion: precision_claims::DataTypeAssertion::Size {
                    bits: precision_binary_model::BitCount::new(8),
                },
            },
            FactValue::DataType {
                assertion: precision_claims::DataTypeAssertion::Size {
                    bits: precision_binary_model::BitCount::new(16),
                },
            },
        ),
        (
            FactValue::Prototype {
                assertion: precision_claims::PrototypeAssertion::ParameterCount {
                    count: precision_binary_model::ElementCount::new(1),
                },
            },
            FactValue::Prototype {
                assertion: precision_claims::PrototypeAssertion::ParameterCount {
                    count: precision_binary_model::ElementCount::new(2),
                },
            },
        ),
        (comment("applicable"), comment("foreign")),
        (
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
            FactValue::NoReturn {
                behavior: ReturnBehavior::Returns,
            },
        ),
        (body(stage, 8), body(stage, 16)),
        (
            FactValue::CallingConvention {
                assertion: precision_claims::ConventionAssertion::Label {
                    name: precision_abi::CallingConventionName::new("applicable").unwrap(),
                },
            },
            FactValue::CallingConvention {
                assertion: precision_claims::ConventionAssertion::Label {
                    name: precision_abi::CallingConventionName::new("foreign").unwrap(),
                },
            },
        ),
        (switch_layout(stage, 8), switch_layout(stage, 16)),
        (switch_targets(stage, 0x2000), switch_targets(stage, 0x3000)),
        (
            reference(stage, Membership::Included),
            reference(stage, Membership::Excluded),
        ),
        (
            FactValue::CallTargets {
                targets: SetAssertion::builder()
                    .members(std::collections::BTreeSet::from([address(stage, 0x2000)]))
                    .extent(SetExtent::Open)
                    .build(),
            },
            FactValue::CallTargets {
                targets: SetAssertion::builder()
                    .members(std::collections::BTreeSet::from([address(stage, 0x3000)]))
                    .extent(SetExtent::Closed)
                    .build(),
            },
        ),
    ]
}
