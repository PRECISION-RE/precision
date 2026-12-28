use precision_binary_model::{ByteCount, StageAddress, StageRange, VirtualAddress};
use precision_claims::{
    CommentText, ConventionAssertion, CrossReference, CrossReferenceKind, DataTypeAssertion,
    FactValue, FunctionBody, Membership, NameRole, PrototypeAssertion, ReferenceAssertion,
    ReturnBehavior, SetAssertion, SetExtent, SwitchEntryEncoding, SwitchLayout, SymbolName,
};
use precision_types::TypeId;
use std::collections::BTreeSet;

pub(crate) fn values() -> Result<Vec<FactValue>, Box<dyn std::error::Error>> {
    let address = StageAddress::RuntimeImage(VirtualAddress::new(0));
    let range = StageRange::new(address, 16)?;
    let type_id = TypeId::from_digest([7; 32]);
    let targets = SetAssertion::builder()
        .members(BTreeSet::from([
            StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
            address,
        ]))
        .extent(SetExtent::Closed)
        .build();
    let mut values = vec![
        FactValue::DataType {
            assertion: DataTypeAssertion::Type { type_id },
        },
        FactValue::Prototype {
            assertion: PrototypeAssertion::Type { type_id },
        },
        FactValue::CallingConvention {
            assertion: ConventionAssertion::StackCleanup {
                bytes: ByteCount::new(u64::MAX),
            },
        },
        FactValue::SwitchLayout {
            layout: SwitchLayout::builder()
                .storage(range)
                .entry_size(ByteCount::new(4))
                .encoding(SwitchEntryEncoding::Relative { base: address })
                .build()?,
        },
        FactValue::SwitchTargets {
            targets: targets.clone(),
        },
        FactValue::CallTargets { targets },
        FactValue::Comment {
            text: CommentText::new("first\nsecond\té_𐀀")?,
        },
        FactValue::FunctionBoundaries {
            body: FunctionBody::new(vec![range])?,
        },
    ];
    for kind in CrossReferenceKind::ALL {
        for membership in [Membership::Included, Membership::Excluded] {
            values.push(FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(CrossReference::builder().target(address).kind(kind).build())
                    .membership(membership)
                    .build(),
            });
        }
    }
    for role in [NameRole::Primary, NameRole::Alias] {
        values.push(FactValue::Name {
            name: SymbolName::new("é_𐀀")?,
            role,
        });
    }
    for behavior in [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn] {
        values.push(FactValue::NoReturn { behavior });
    }
    Ok(values)
}
