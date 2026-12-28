use super::super::{
    publication_mapping::NativePublicationMapping,
    test_support::{cache_outcomes, initiating_response, result_revisions},
};
use super::*;
use crate::mapping::{
    response::ResponseEncoding, tracked_attribution_mapping::TrackedAttributionMapping,
};
use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
use precision_binary_model::InputIdentity;
use precision_journal::Sequence;
use precision_resource_bounds::ResourceBounds;

#[test]
fn candidate_item_keeps_the_original_observed_stamp_and_full_response_framing() {
    let (read, observed) = result_revisions();
    let publication_revision = AnalysisRevision::builder()
        .canonical(Sequence::new(u64::MAX))
        .derived(Sequence::new(u64::MAX))
        .incarnation(read.incarnation)
        .view(read.view)
        .build();
    let prepared = PreparedNativeProjection::builder()
        .namespace_id(InputIdentity::of_content(b"candidate-envelope").to_string())
        .read_revision(AnalysisRevisionMapping::revision(read))
        .report(wire::AnalyzeStaticResponse {
            producer: "original escaped é\"\\\n".repeat(128),
            ..Default::default()
        })
        .build();
    let empty = initiating_response();
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let measure = ResponseMeasure::new(encoding, &empty).unwrap();
        for cache in cache_outcomes() {
            let bounds = ResourceBounds::default();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut budget = PassBudget::new(&context);
            budget.charge_payload(32).unwrap();
            let (item_bytes, _) = NativeRecomputeMeasure::candidate_with_work(
                &prepared,
                read,
                observed,
                NativeCachePreparation::Complete(&cache),
                &measure,
                &mut budget,
            )
            .unwrap();
            let contribution =
                NativeRecomputeMeasure::contribution(item_bytes, &measure, &mut budget).unwrap();
            let actual =
                NativeRecomputeMeasure::prefix(&empty, 1, contribution, &measure, &mut budget)
                    .unwrap();
            let mut expected = 0;
            for publication in [
                PublicationOutcome::Stored {
                    revision: publication_revision,
                },
                PublicationOutcome::Unchanged {
                    revision: publication_revision,
                },
                PublicationOutcome::Stale {
                    revision: publication_revision,
                },
                PublicationOutcome::Excluded {
                    revision: publication_revision,
                },
            ] {
                let result = wire::NativeAnalysisResult {
                    namespace_id: prepared.namespace_id.clone(),
                    read_revision: prepared.read_revision.clone().into(),
                    report: prepared.report.clone().into(),
                    publication: NativePublicationMapping::publication(&publication).into(),
                    cache: NativePublicationMapping::cache(&cache).into(),
                    ..Default::default()
                };
                let response = wire::RecomputeSelectedAnalysisResponse {
                    results: vec![wire::NativeRecomputeResult {
                        namespace_id: prepared.namespace_id.clone(),
                        observed_revision: AnalysisRevisionMapping::revision(observed).into(),
                        outcome: Some(wire::native_recompute_result::Outcome::Published(Box::new(
                            result,
                        ))),
                        ..Default::default()
                    }],
                    ..empty.clone()
                };
                expected = expected.max(encoding.length(&response).unwrap());
            }
            assert_eq!(actual, expected, "{codec:?} {cache:?}");
        }
    }
}

#[test]
fn original_empty_envelope_admits_every_retained_attribution_shape_before_encoding() {
    use precision_attribution::{
        AttributionRecord, AuthorName, DecisionOrigin, LlmParticipation, ModelName,
        ReducedAttribution,
    };
    let client = ClientName::new("client-é\"\\").unwrap();
    let mut attributions = vec![TrackedAttribution::Minimal(MinimalAttribution::new(
        client.clone(),
    ))];
    for origin in [DecisionOrigin::Human, DecisionOrigin::Llm] {
        attributions.push(TrackedAttribution::Reduced(ReducedAttribution::new(
            client.clone(),
            origin,
        )));
    }
    for participation in [
        None,
        Some(LlmParticipation::new(None, DecisionOrigin::Human)),
        Some(LlmParticipation::new(None, DecisionOrigin::Llm)),
        Some(LlmParticipation::new(
            Some(ModelName::new("model-é\"\\").unwrap()),
            DecisionOrigin::Human,
        )),
        Some(LlmParticipation::new(
            Some(ModelName::new("model-é\"\\").unwrap()),
            DecisionOrigin::Llm,
        )),
    ] {
        attributions.push(TrackedAttribution::Complete(
            AttributionRecord::builder()
                .client(client.clone())
                .author(AuthorName::new("author-é\"\\").unwrap())
                .maybe_llm(participation)
                .build(),
        ));
    }
    assert_eq!(attributions.len(), 8);
    for attribution in attributions {
        let response = wire::RecomputeSelectedAnalysisResponse {
            initiated_by: TrackedAttributionMapping::attribution(&attribution).into(),
            ..Default::default()
        };
        for codec in [
            connectrpc::CodecFormat::Proto,
            connectrpc::CodecFormat::Json,
        ] {
            let encoding = ResponseEncoding::new(codec);
            let expected = encoding.length(&response).unwrap();
            let bounds = ResourceBounds::default();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut budget = PassBudget::new(&context);
            budget.charge_payload(32).unwrap();
            let mut actual = None;
            let allocations = allocation_counter::measure(|| {
                actual = Some(
                    NativeRecomputeMeasure::empty_response(&response, encoding, &mut budget)
                        .unwrap(),
                );
            });
            assert_eq!(actual.unwrap().length(&response, &[]).unwrap(), expected);
            if encoding.is_json() {
                assert_eq!(allocations.bytes_total, 0);
            } else {
                let mut cache = buffa::SizeCache::new();
                buffa::checked_encode_size(buffa::Message::compute_size(&response, &mut cache))
                    .unwrap();
                assert_eq!(
                    allocations.bytes_total,
                    u64::try_from(cache.reserve()).unwrap() * size_of::<u32>() as u64
                );
            }
        }
    }
}

#[test]
fn original_sibling_and_published_frame_refusal_precede_the_metadata_callback() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let (observed, _) = result_revisions();
    let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    let mut budget = PassBudget::new(&context);
    budget.charge_payload(32).unwrap();
    let mut reached = false;
    let error = NativeRecomputeMeasure::with_published_metadata_view(
        "namespace",
        observed,
        &mut budget,
        |_, _, _| {
            reached = true;
            Ok(())
        },
    )
    .unwrap_err();
    assert!(!reached);
    let error = crate::ErrorCodes::of(error);
    assert!(
        matches!(super::super::test_support::bound(&error), ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 32,
        attempted,
    } if *attempted == 32 + NativeRecomputeMeasure::PUBLISHED_VIEW_BYTES as u64)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn published_items_and_attributed_response_prefix_match_complete_generated_encoders() {
    let (read_revision, published_revision) = result_revisions();
    let observed_revision = AnalysisRevision::builder()
        .canonical(Sequence::new(99))
        .derived(Sequence::new(u64::MAX))
        .incarnation(InputIdentity::of_content(b"recompute-observed-store"))
        .view(InputIdentity::of_content(b"recompute-observed-view"))
        .build();
    let empty = initiating_response();
    let prior = wire::NativeRecomputeResult {
        namespace_id: InputIdentity::of_content(b"earlier-refused-result").to_string(),
        observed_revision: AnalysisRevisionMapping::revision(published_revision).into(),
        outcome: Some(wire::native_recompute_result::Outcome::Refused(Box::new(
            wire::NativeOperationRefusal {
                code: "failed_precondition".to_owned(),
                message: "original refusal é\"\\\n".to_owned(),
                ..Default::default()
            },
        ))),
        ..Default::default()
    };
    for count in [0, 1, 127, 128, 16_383, 16_384] {
        let report = wire::AnalyzeStaticResponse {
            producer: "é\"\\\n".repeat(count),
            ..Default::default()
        };
        let prepared = PreparedNativeProjection::builder()
            .namespace_id(InputIdentity::of_content(b"published-recompute-namespace").to_string())
            .read_revision(AnalysisRevisionMapping::revision(read_revision))
            .report(report.clone())
            .build();
        for publication in [
            PublicationOutcome::Stored {
                revision: published_revision,
            },
            PublicationOutcome::Unchanged {
                revision: published_revision,
            },
            PublicationOutcome::Stale {
                revision: published_revision,
            },
            PublicationOutcome::Excluded {
                revision: published_revision,
            },
        ] {
            for cache in cache_outcomes() {
                let item = wire::NativeRecomputeResult {
                    namespace_id: prepared.namespace_id.clone(),
                    observed_revision: AnalysisRevisionMapping::revision(observed_revision).into(),
                    outcome: Some(wire::native_recompute_result::Outcome::Published(Box::new(
                        wire::NativeAnalysisResult {
                            namespace_id: prepared.namespace_id.clone(),
                            read_revision: prepared.read_revision.clone().into(),
                            report: report.clone().into(),
                            publication: NativePublicationMapping::publication(&publication).into(),
                            cache: NativePublicationMapping::cache(&cache).into(),
                            ..Default::default()
                        },
                    ))),
                    ..Default::default()
                };
                let complete = wire::RecomputeSelectedAnalysisResponse {
                    results: vec![prior.clone(), item.clone()],
                    ..empty.clone()
                };
                for codec in [
                    connectrpc::CodecFormat::Proto,
                    connectrpc::CodecFormat::Json,
                ] {
                    let encoding = ResponseEncoding::new(codec);
                    let measure = ResponseMeasure::new(encoding, &empty).unwrap();
                    let expected = encoding.length(&item).unwrap();
                    let prior_bytes = encoding.length(&prior).unwrap();
                    let actual = match codec {
                        connectrpc::CodecFormat::Proto => {
                            connectrpc::codec::encode_proto(&complete).unwrap().len()
                        }
                        connectrpc::CodecFormat::Json => {
                            connectrpc::codec::encode_json(&complete).unwrap().len()
                        }
                        _ => panic!("a case this test does not drive"),
                    };
                    let bounds = ResourceBounds::default();
                    let context = precision_fixtures::checked_pass_context(
                        &bounds,
                        PassBudget::resource_declarations(),
                    );
                    let mut budget = PassBudget::new(&context);
                    budget.charge_payload(32).unwrap();
                    let metadata = wire::NativeRecomputeResult {
                        namespace_id: prepared.namespace_id.clone(),
                        observed_revision: AnalysisRevisionMapping::revision(observed_revision)
                            .into(),
                        outcome: Some(wire::native_recompute_result::Outcome::Published(
                            Box::default(),
                        )),
                        ..Default::default()
                    };
                    let metadata_bytes = match codec {
                        connectrpc::CodecFormat::Proto => {
                            connectrpc::codec::encode_proto(&metadata).unwrap()
                        }
                        connectrpc::CodecFormat::Json => {
                            connectrpc::codec::encode_json(&metadata).unwrap()
                        }
                        _ => panic!("a case this test does not drive"),
                    };
                    NativeRecomputeMeasure::with_published_metadata_view(
                        &prepared.namespace_id,
                        observed_revision,
                        &mut budget,
                        |view, _, work| {
                            let bytes: bytes::Bytes = match codec {
                                connectrpc::CodecFormat::Proto => {
                                    buffa::ViewEncode::try_encode_to_vec(&view).unwrap().into()
                                }
                                connectrpc::CodecFormat::Json => {
                                    connectrpc::codec::encode_json(&view).unwrap()
                                }
                                _ => panic!("a case this test does not drive"),
                            };
                            assert_eq!(bytes, metadata_bytes);
                            let mut cache = buffa::SizeCache::new();
                            buffa::checked_encode_size(buffa::ViewEncode::compute_size(
                                &view, &mut cache,
                            ))
                            .unwrap();
                            assert_eq!(cache.reserve(), work.message_slots);
                            Ok(())
                        },
                    )
                    .unwrap();
                    let measured = NativeRecomputeMeasure::published(
                        &prepared,
                        read_revision,
                        observed_revision,
                        &publication,
                        &cache,
                        &measure,
                        &mut budget,
                    )
                    .unwrap();
                    assert_eq!(measured, expected, "codec={codec:?} count={count}");
                    let previous =
                        NativeRecomputeMeasure::contribution(prior_bytes, &measure, &mut budget)
                            .unwrap();
                    let next =
                        NativeRecomputeMeasure::contribution(measured, &measure, &mut budget)
                            .unwrap();
                    let response = measure
                        .length(&empty, &[("results", 2, previous + next)])
                        .unwrap();
                    assert_eq!(response, actual as u64, "codec={codec:?} count={count}");
                }
            }
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn original_prepaid_refusal_content_measures_complete_item_prefix_and_terminal_without_extraction()
{
    use super::super::{
        admission::{NativeProjectionAdmission, NativeRefusalReservation},
        test_support::long_public_refusal,
    };
    let (observed, _) = result_revisions();
    let namespace = InputIdentity::of_content(b"opaque-refused-item").to_string();
    let empty = initiating_response();
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(65_536)
        .build();
    let (owner, context) = NativeProjectionAdmission::owned_context(
        &bounds,
        std::sync::Arc::new(precision_clock::SystemClock),
    );
    let mut budget = PassBudget::new(&context);
    budget.charge_payload(32).unwrap();
    let cause = long_public_refusal();
    let prepared = NativeRefusalReservation::reserve(&mut budget)
        .unwrap()
        .prepare(&cause)
        .unwrap();
    let mut measured = Vec::new();
    let mut encoded_items = Vec::new();
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let measure = ResponseMeasure::new(ResponseEncoding::new(codec), &empty).unwrap();
        prepared
            .with_view(&mut budget, |refusal, budget| {
                NativeRecomputeMeasure::with_refused_view(
                    &namespace,
                    observed,
                    refusal,
                    budget,
                    |view, _, work| {
                        let bytes: bytes::Bytes = match codec {
                            connectrpc::CodecFormat::Proto => {
                                buffa::ViewEncode::try_encode_to_vec(&view).unwrap().into()
                            }
                            connectrpc::CodecFormat::Json => {
                                connectrpc::codec::encode_json(&view).unwrap()
                            }
                            _ => panic!("a case this test does not drive"),
                        };
                        let mut cache = buffa::SizeCache::new();
                        buffa::checked_encode_size(buffa::ViewEncode::compute_size(
                            &view, &mut cache,
                        ))
                        .unwrap();
                        assert_eq!(cache.reserve(), work.message_slots);
                        encoded_items.push(bytes);
                        Ok(())
                    },
                )
            })
            .unwrap()
            .unwrap();
        let item = prepared
            .with_view(&mut budget, |refusal, budget| {
                NativeRecomputeMeasure::refused(&namespace, observed, refusal, &measure, budget)
            })
            .unwrap()
            .unwrap();
        let contribution =
            NativeRecomputeMeasure::contribution(item, &measure, &mut budget).unwrap();
        let parent = measure
            .length(&empty, &[("results", 1, contribution)])
            .unwrap();
        let terminal = prepared
            .with_view(&mut budget, |view, budget| {
                NativeRecomputeMeasure::terminal_view(&view, &measure, budget)
            })
            .unwrap()
            .unwrap();
        let complete =
            NativeRecomputeMeasure::with_stop(parent, terminal, &measure, &mut budget).unwrap();
        measured.push((codec, item, terminal, complete));
    }
    let refusal = prepared.complete(&owner).unwrap();
    assert_eq!(refusal.code, crate::ErrorCodes::code(&cause).as_str());
    assert_eq!(refusal.message, crate::ErrorCodes::public_message(&cause));
    let item = wire::NativeRecomputeResult {
        namespace_id: namespace,
        observed_revision: AnalysisRevisionMapping::revision(observed).into(),
        outcome: Some(wire::native_recompute_result::Outcome::Refused(Box::new(
            refusal.clone(),
        ))),
        ..Default::default()
    };
    let complete = wire::RecomputeSelectedAnalysisResponse {
        results: vec![item.clone()],
        stop: refusal.clone().into(),
        ..empty
    };
    for ((codec, item_bytes, terminal_bytes, complete_bytes), encoded_item) in
        measured.into_iter().zip(encoded_items)
    {
        let encoding = ResponseEncoding::new(codec);
        let actual_item = match codec {
            connectrpc::CodecFormat::Proto => connectrpc::codec::encode_proto(&item).unwrap(),
            connectrpc::CodecFormat::Json => connectrpc::codec::encode_json(&item).unwrap(),
            _ => panic!("a case this test does not drive"),
        };
        assert_eq!(encoded_item, actual_item);
        assert_eq!(item_bytes, encoding.length(&item).unwrap());
        assert_eq!(terminal_bytes, encoding.length(&refusal).unwrap());
        let bytes = match codec {
            connectrpc::CodecFormat::Proto => connectrpc::codec::encode_proto(&complete).unwrap(),
            connectrpc::CodecFormat::Json => connectrpc::codec::encode_json(&complete).unwrap(),
            _ => panic!("a case this test does not drive"),
        };
        assert_eq!(complete_bytes, bytes.len() as u64);
    }
}
