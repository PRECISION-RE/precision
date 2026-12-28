use super::*;
use connectrpc::CodecFormat;
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::pagination::v1::PageRefusal;

#[test]
fn absent_terminal_addition_matches_actual_encoders_with_empty_and_nonempty_parents() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let bare = wire::RecomputeSelectedAnalysisResponse::default();
        let measure = ResponseMeasure::new(encoding, &bare).unwrap();
        let default_payload = wire::NativeOperationRefusal::default();
        let singleton = wire::RecomputeSelectedAnalysisResponse {
            stop: default_payload.clone().into(),
            ..Default::default()
        };
        let singleton_bytes = encoding.length(&singleton).unwrap();
        let bare_bytes = encoding.length(&bare).unwrap();
        let default_bytes = encoding.length(&default_payload).unwrap();
        for parent in [
            bare.clone(),
            wire::RecomputeSelectedAnalysisResponse {
                initiated_by:
                    precision_contract::precision::annotation::v1::TrackedAttribution::default()
                        .into(),
                ..Default::default()
            },
            wire::RecomputeSelectedAnalysisResponse {
                results: vec![wire::NativeRecomputeResult::default()],
                ..Default::default()
            },
        ] {
            for length in [0, 1, 127, 128, 16_383, 16_384] {
                let terminal = wire::NativeOperationRefusal {
                    code: "failed_precondition".to_owned(),
                    message: "é\"\\\n".repeat(length),
                    ..Default::default()
                };
                let complete = wire::RecomputeSelectedAnalysisResponse {
                    stop: terminal.clone().into(),
                    ..parent.clone()
                };
                let expected = match codec {
                    CodecFormat::Proto => connectrpc::codec::encode_proto(&complete).unwrap().len(),
                    CodecFormat::Json => connectrpc::codec::encode_json(&complete).unwrap().len(),
                    _ => panic!("a case this test does not drive"),
                };
                assert_eq!(
                    measure
                        .add_absent_message(
                            encoding.length(&parent).unwrap(),
                            singleton_bytes,
                            bare_bytes,
                            default_bytes,
                            encoding.length(&terminal).unwrap()
                        )
                        .unwrap(),
                    expected as u64
                );
            }
        }
        assert_eq!(
            measure.add_absent_message(0, 1, 2, 0, 0).unwrap_err().code,
            ErrorCode::Internal
        );
        assert_eq!(
            measure
                .add_absent_message(u64::MAX, 1, 0, 0, 1)
                .unwrap_err()
                .code,
            ErrorCode::Internal
        );
        assert_eq!(
            ResponseMeasure::repeated_contribution(0, 1)
                .unwrap_err()
                .code,
            ErrorCode::Internal
        );
        assert_eq!(
            ResponseMeasure::repeated_contribution(u64::MAX, 0).unwrap(),
            u64::MAX
        );
    }
}

fn response(
    items: Vec<String>,
    refusals: Vec<PageRefusal>,
    token: &str,
) -> wire::ListNativeClaimOwnersResponse {
    wire::ListNativeClaimOwnersResponse {
        namespaces: items,
        refusals,
        next_page_token: token.to_owned(),
        ..Default::default()
    }
}

#[test]
fn array_contributions_equal_the_complete_encoder_for_each_shape_and_codec() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let empty = response(Vec::new(), Vec::new(), "");
        let measure = ResponseMeasure::new(encoding, &empty).unwrap();
        let items = ["plain".to_owned(), "quoted\"\\\nété".to_owned()];
        let refusals = ["first", "escaped\"\\\nété"].map(|identity| PageRefusal {
            item_id: identity.to_owned(),
            bound: "api-response-size".to_owned(),
            limit: 641,
            attempted: 1001,
            ..Default::default()
        });
        for item_count in 0..=items.len() {
            for refusal_count in 0..=refusals.len() {
                let kept = items[..item_count].to_vec();
                let refused = refusals[..refusal_count].to_vec();
                let kept_bytes = kept
                    .iter()
                    .map(|item| {
                        measure
                            .contribution(item, &response(vec![item.clone()], Vec::new(), ""))
                            .unwrap()
                    })
                    .sum();
                let refusal_bytes = refused
                    .iter()
                    .map(|item| {
                        measure
                            .contribution(item, &response(Vec::new(), vec![item.clone()], ""))
                            .unwrap()
                    })
                    .sum();
                for token in ["", "cursor\"\\\nété"] {
                    let predicted = measure
                        .length(
                            &response(Vec::new(), Vec::new(), token),
                            &[
                                ("namespaces", item_count, kept_bytes),
                                ("refusals", refusal_count, refusal_bytes),
                            ],
                        )
                        .unwrap();
                    let actual = response(kept.clone(), refused.clone(), token);
                    assert_eq!(predicted, actual_length(&actual, codec));
                    measure.verify(&actual, predicted).unwrap();
                }
            }
        }
    }
}

#[test]
fn an_incorrect_predicted_length_fails_closed() {
    let encoding = ResponseEncoding::new(CodecFormat::Json);
    let empty = response(Vec::new(), Vec::new(), "");
    let measure = ResponseMeasure::new(encoding, &empty).unwrap();
    assert!(
        measure
            .verify(&empty, encoding.length(&empty).unwrap() + 1)
            .is_err()
    );
}

#[test]
fn a_present_default_revision_and_payload_arrays_have_exact_envelope_lengths() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let make = |items: Vec<wire::NativeNamespaceSummary>, token: &str| {
            wire::ListNativeNamespacesResponse {
                revision: precision_contract::precision::annotation::v1::AnalysisRevision::default(
                )
                .into(),
                namespaces: items,
                next_page_token: token.to_owned(),
                ..Default::default()
            }
        };
        let measure = ResponseMeasure::new(encoding, &make(Vec::new(), "")).unwrap();
        let item = wire::NativeNamespaceSummary {
            namespace_id: "é\"\\".to_owned(),
            ..Default::default()
        };
        let contribution = measure
            .contribution(&item, &make(vec![item.clone()], ""))
            .unwrap();
        for token in ["", "next"] {
            let predicted = measure
                .length(&make(Vec::new(), token), &[("namespaces", 1, contribution)])
                .unwrap();
            assert_eq!(
                predicted,
                actual_length(&make(vec![item.clone()], token), codec)
            );
        }
    }
}

fn actual_length<R: Message + Serialize>(response: &R, codec: CodecFormat) -> u64 {
    let bytes = match codec {
        CodecFormat::Proto => connectrpc::codec::encode_proto(response).unwrap(),
        CodecFormat::Json => connectrpc::codec::encode_json(response).unwrap(),
        _ => panic!("unsupported test codec"),
    };
    u64::try_from(bytes.len()).unwrap()
}

#[test]
fn unary_result_arrays_and_terminal_diagnostics_have_exact_complete_lengths() {
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let response = |results, stop| wire::RecomputeSelectedAnalysisResponse {
            results,
            stop,
            ..Default::default()
        };
        let empty = response(Vec::new(), buffa::MessageField::default());
        let measure = ResponseMeasure::new(ResponseEncoding::new(codec), &empty).unwrap();
        let item = wire::NativeRecomputeResult {
            namespace_id: "a".repeat(64),
            outcome: Some(wire::native_recompute_result::Outcome::Refused(Box::new(
                wire::NativeOperationRefusal {
                    code: "resource_exhausted".to_owned(),
                    message: "quote\"\\\nété".repeat(128),
                    ..Default::default()
                },
            ))),
            ..Default::default()
        };
        let contribution = measure
            .contribution(
                &item,
                &response(vec![item.clone()], buffa::MessageField::default()),
            )
            .unwrap();
        for count in 0..=3 {
            for stop in [
                empty.stop.clone(),
                wire::NativeOperationRefusal {
                    code: "resource_exhausted".to_owned(),
                    message: "terminal\"\\\n".to_owned(),
                    ..Default::default()
                }
                .into(),
            ] {
                let measured = measure
                    .length(
                        &response(Vec::new(), stop.clone()),
                        &[("results", count, contribution * count as u64)],
                    )
                    .unwrap();
                let complete = response(vec![item.clone(); count], stop);
                assert_eq!(measured, actual_length(&complete, codec));
                measure.verify(&complete, measured).unwrap();
            }
        }
    }
}

#[test]
fn present_nested_payload_replacement_preserves_both_codec_frames_at_actual_boundaries() {
    use wire::native_recompute_result::Outcome;
    let item = |refusal| wire::NativeRecomputeResult {
        namespace_id: "namespace".to_owned(),
        outcome: Some(Outcome::Refused(Box::new(refusal))),
        ..Default::default()
    };
    let response = |value| wire::RecomputeSelectedAnalysisResponse {
        results: vec![value],
        ..Default::default()
    };
    let previous = wire::NativeOperationRefusal::default();
    let previous_item = item(previous.clone());
    let previous_response = response(previous_item.clone());
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let encoding = ResponseEncoding::new(codec);
        let measure = ResponseMeasure::new(
            encoding,
            &wire::RecomputeSelectedAnalysisResponse::default(),
        )
        .unwrap();
        for (payload, expected_proto) in [(104, 127), (105, 128), (16359, 16383), (16360, 16384)] {
            for escaped in [false, true] {
                let replacement = wire::NativeOperationRefusal {
                    code: "failed_precondition".to_owned(),
                    message: if escaped {
                        "é\"\\\n".repeat(payload)
                    } else {
                        "a".repeat(payload)
                    },
                    ..Default::default()
                };
                if !escaped {
                    assert_eq!(
                        actual_length(&replacement, CodecFormat::Proto),
                        expected_proto
                    );
                }
                let actual_item = item(replacement.clone());
                let measured_item = measure
                    .replace_present_message(
                        actual_length(&previous_item, codec),
                        actual_length(&previous, codec),
                        actual_length(&replacement, codec),
                    )
                    .unwrap();
                assert_eq!(measured_item, actual_length(&actual_item, codec));
                let measured_response = measure
                    .replace_present_message(
                        actual_length(&previous_response, codec),
                        actual_length(&previous_item, codec),
                        measured_item,
                    )
                    .unwrap();
                assert_eq!(
                    measured_response,
                    actual_length(&response(actual_item), codec)
                );
            }
        }
    }
}

#[test]
fn nested_replacement_preserves_checked_arithmetic_and_typed_codec_limit() {
    use std::error::Error;
    for codec in [CodecFormat::Proto, CodecFormat::Json] {
        let measure =
            ResponseMeasure::new(ResponseEncoding::new(codec), &response(vec![], vec![], ""))
                .unwrap();
        for (parent, previous, replacement) in [(0, 1, 0), (u64::MAX, 0, 1)] {
            let cause = measure
                .replace_present_message(parent, previous, replacement)
                .unwrap_err();
            assert_eq!(cause.code, connectrpc::ErrorCode::Internal);
        }
    }
    let measure = ResponseMeasure::new(
        ResponseEncoding::new(CodecFormat::Proto),
        &response(vec![], vec![], ""),
    )
    .unwrap();
    let cause = measure.replace_present_message(0, 0, u64::MAX).unwrap_err();
    assert_eq!(cause.code, connectrpc::ErrorCode::ResourceExhausted);
    assert!(matches!(
        cause.source().unwrap().downcast_ref::<buffa::EncodeError>(),
        Some(buffa::EncodeError::MessageTooLarge)
    ));
}
