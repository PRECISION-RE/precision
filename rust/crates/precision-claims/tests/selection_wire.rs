//! Complete selected-analysis traversal through the actual retained model graph.

use std::ops::ControlFlow;

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
    TrackingLevel,
};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{
    AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
    SelectedAnalysisSet,
};
use precision_wire_model::{WireNode, project};

mod wire_support;
use wire_support::assert_root;

fn selection(
    namespace: u8,
    level: TrackingLevel,
    llm: bool,
) -> Result<SelectedAnalysis, precision_bounded_text::TextValueError> {
    let mut attribution = AttributionRecord::builder()
        .client(ClientName::new("cli-𐐀")?)
        .author(AuthorName::new("auteur-é")?)
        .build();
    if llm {
        attribution = AttributionRecord::builder()
            .client(attribution.client().clone())
            .author(attribution.author().clone())
            .llm(LlmParticipation::new(
                Some(ModelName::new("modèle-𐐀")?),
                DecisionOrigin::Llm,
            ))
            .build();
    }
    Ok(SelectedAnalysis::builder()
        .namespace(NamespaceId::new(InputIdentity::from_digest(
            [namespace; 32],
        )))
        .request(
            AnalysisRequest::builder()
                .input(InputIdentity::of_content(b"actual input"))
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("native-𐐀")?)
                        .version(ProducerVersion::new("fixture")?)
                        .build(),
                )
                .additional_entries(vec![
                    VirtualAddress::new(0),
                    VirtualAddress::new(1),
                    VirtualAddress::new(9_007_199_254_740_992),
                    VirtualAddress::new(u64::MAX),
                ])
                .minimum_string_characters(u32::MAX)
                .build(),
        )
        .selected_by(level.project(&attribution))
        .build())
}

#[test]
fn full_selection_views_keep_all_actual_records_and_nested_attribution() {
    for level in TrackingLevel::ALL {
        for llm in [false, true] {
            let first = selection(1, level, llm).unwrap();
            let second = selection(2, level, llm).unwrap();
            let selections = SelectedAnalysisSet::new(vec![second, first.clone(), first]).unwrap();
            assert_eq!(selections.selections().len(), 2);
            let expected = serde_json::to_value(&selections).unwrap();
            for _ in 0..2 {
                assert_root(&selections, &expected);
            }
            let projected = project(&selections, &mut |node| {
                let WireNode::Sequence(sequence) = node else {
                    panic!("selection set is a sequence")
                };
                let mut visits = 0;
                assert_eq!(
                    sequence.visit_elements(&mut |node| {
                        let WireNode::Object(object) = node else {
                            panic!("selected record is an object")
                        };
                        assert!(std::ptr::addr_eq(
                            object,
                            selections.selections().get(visits).unwrap()
                        ));
                        visits += 1;
                        ControlFlow::Continue(())
                    }),
                    ControlFlow::Continue(())
                );
                assert_eq!(visits, selections.selections().len());
                assert_eq!(
                    sequence.visit_elements(&mut |_| ControlFlow::Break(())),
                    ControlFlow::Break(())
                );
                ControlFlow::Continue(())
            });
            assert!(matches!(
                projected,
                Ok(precision_wire_model::Projection::Completed)
            ));
            let decoded: SelectedAnalysisSet = serde_json::from_value(expected).unwrap();
            assert_eq!(decoded, selections);
        }
    }
    let first = selection(1, TrackingLevel::Complete, false).unwrap();
    let changed = selection(1, TrackingLevel::Complete, true).unwrap();
    assert!(SelectedAnalysisSet::new(vec![first, changed]).is_err());
}
