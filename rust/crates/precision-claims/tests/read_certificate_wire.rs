//! Complete read certificate and native reference traversal through actual model declarations.

use std::ops::ControlFlow;

use precision_abi::{ParameterIndex, ReturnIndex};
use precision_binary_model::{FileOffset, ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    CrossReferenceKind, Element, FactComponent, FactKey, FactKind, NamespaceId, NativeReference,
    NativeReturnQuery, ReadCertificate, ReadObservation, ReadSelector,
};
use precision_types::{FieldIndex, FieldProperty, TypeId};
use precision_wire_model::{WireNode, project};

mod wire_support;
use wire_support::assert_root;

fn read_selectors(input: InputIdentity, mapping: InputIdentity) -> Vec<ReadSelector> {
    let mut selectors = vec![
        ReadSelector::Selection,
        ReadSelector::Policy,
        ReadSelector::Upstream {
            namespace: NamespaceId::new(input),
        },
    ];
    let mut components = vec![
        None,
        Some(FactComponent::TypeShape {}),
        Some(FactComponent::TypeSize {}),
        Some(FactComponent::ParameterCount {}),
        Some(FactComponent::ParameterList {}),
        Some(FactComponent::StackCleanup {}),
    ];
    for index in [0, 1, u32::MAX] {
        components.extend([
            Some(FactComponent::Parameter {
                index: ParameterIndex::new(index),
            }),
            Some(FactComponent::Return {
                index: ReturnIndex::new(index),
            }),
        ]);
        for property in [
            FieldProperty::Presence,
            FieldProperty::Name,
            FieldProperty::Type,
            FieldProperty::Offset,
            FieldProperty::Size,
        ] {
            components.push(Some(FactComponent::Field {
                index: FieldIndex::new(index),
                property,
            }));
        }
    }
    for kind in FactKind::ALL {
        for stage in [
            None,
            Some(ImageStage::FileImage),
            Some(ImageStage::RuntimeImage),
        ] {
            for input in [None, Some(input)] {
                selectors.push(ReadSelector::Enumeration { input, stage, kind });
            }
        }
        selectors.push(ReadSelector::Unmapped {
            input,
            address: VirtualAddress::new(u64::MAX),
            mapping,
            kind,
        });
        for element in [
            Element::new(input, StageAddress::FileImage(FileOffset::new(0))),
            Element::new(
                input,
                StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
            ),
            Element::Type {
                type_id: TypeId::from_digest([7; 32]),
            },
        ] {
            for component in &components {
                let mut fact = FactKey::builder().element(element).kind(kind).build();
                if let Some(component) = component {
                    fact = fact.with_component(*component);
                }
                selectors.push(ReadSelector::Fact { fact });
            }
        }
    }
    selectors
}

#[test]
fn complete_read_selectors_preserve_every_actual_component_and_observation() {
    let input = InputIdentity::of_content(b"actual input");
    let mapping = InputIdentity::of_content(b"actual mapping");
    let selectors = read_selectors(input, mapping);
    let mut observations = Vec::new();
    for (index, selector) in selectors.iter().enumerate() {
        for suppressed in [false, true] {
            let query = NativeReturnQuery::builder()
                .selector(selector.clone())
                .suppressed(suppressed)
                .build();
            assert_root(&query, &serde_json::to_value(&query).unwrap());
        }
        observations.push(
            ReadObservation::builder()
                .selector(selector.clone())
                .witness(InputIdentity::of_content(&index.to_be_bytes()))
                .build(),
        );
    }
    let count = observations.len();
    observations.push(observations.first().unwrap().clone());
    observations.push(
        ReadObservation::builder()
            .selector(ReadSelector::Selection)
            .witness(mapping)
            .build(),
    );
    observations.reverse();
    let certificate = ReadCertificate::new(observations);
    assert_eq!(certificate.observations().len(), count + 1);
    assert_eq!(
        certificate
            .observations()
            .iter()
            .filter(|observation| { observation.selector() == &ReadSelector::Selection })
            .count(),
        2
    );
    for pair in certificate.observations().windows(2) {
        assert!(
            pair[0]
                .selector()
                .cmp(pair[1].selector())
                .then_with(|| pair[0].witness().cmp(&pair[1].witness()))
                .is_lt()
        );
    }
    for _ in 0..2 {
        assert_root(&certificate, &serde_json::to_value(&certificate).unwrap());
    }
    let projected = project(&certificate, &mut |node| {
        let WireNode::Sequence(sequence) = node else {
            panic!("certificate is an observation sequence")
        };
        let mut index = 0;
        assert_eq!(
            sequence.visit_elements(&mut |node| {
                let WireNode::Object(object) = node else {
                    panic!("observation is an object")
                };
                assert!(std::ptr::addr_eq(
                    object,
                    certificate.observations().get(index).unwrap()
                ));
                index += 1;
                ControlFlow::Continue(())
            }),
            ControlFlow::Continue(())
        );
        assert_eq!(index, certificate.observations().len());
        let mut visits = 0;
        assert_eq!(
            sequence.visit_elements(&mut |_| {
                visits += 1;
                ControlFlow::Break(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!(visits, 1);
        ControlFlow::Continue(())
    });
    assert!(matches!(
        projected,
        Ok(precision_wire_model::Projection::Completed)
    ));
    let empty = ReadCertificate::new(Vec::new());
    assert_root(&empty, &serde_json::json!([]));
    let decoded: ReadCertificate =
        serde_json::from_value(serde_json::to_value(&certificate).unwrap()).unwrap();
    assert_eq!(decoded, certificate);
}

#[test]
fn native_reference_views_keep_both_stages_bytes_and_every_relation_kind() {
    for kind in CrossReferenceKind::ALL {
        for source in [
            StageAddress::FileImage(FileOffset::new(u64::MAX)),
            StageAddress::RuntimeImage(VirtualAddress::new(0)),
        ] {
            let reference = NativeReference::builder()
                .input(InputIdentity::of_content(b"actual input"))
                .instruction(VirtualAddress::new(9_007_199_254_740_992))
                .source(source)
                .target(StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)))
                .kind(kind)
                .bytes(vec![0, 1, 127, 128, 255])
                .build();
            for _ in 0..2 {
                assert_root(&reference, &serde_json::to_value(&reference).unwrap());
            }
        }
    }
}
