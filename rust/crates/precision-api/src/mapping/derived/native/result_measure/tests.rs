use super::super::test_support::{cache_outcomes, result_revisions};
use super::*;
use crate::mapping::response::ResponseEncoding;
use precision_binary_model::InputIdentity;
use precision_resource_bounds::ResourceBounds;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn prospective_results_cover_each_actual_publication_and_cache_alternative() {
    let (read, stamp) = result_revisions();
    let largest_stamp = AnalysisRevision::builder()
        .canonical(precision_journal::Sequence::new(u64::MAX))
        .derived(precision_journal::Sequence::new(u64::MAX))
        .incarnation(stamp.incarnation)
        .view(stamp.view)
        .build();
    let prepared = PreparedNativeProjection::builder()
        .namespace_id(InputIdentity::of_content(b"prospective-namespace").to_string())
        .read_revision(AnalysisRevisionMapping::revision(read))
        .report(wire::AnalyzeStaticResponse {
            producer: "original é\"\\\nreport".repeat(128),
            functions: vec![
                wire::StaticFunctionCandidate {
                    entry: u64::MAX,
                    ..Default::default()
                };
                100
            ],
            ..Default::default()
        })
        .build();
    let outcomes = cache_outcomes();
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let measure = ResponseMeasure::new(
            encoding,
            &wire::RecomputeSelectedAnalysisResponse::default(),
        )
        .unwrap();
        for publish in [false, true] {
            for cache in &outcomes {
                let preparation = if publish {
                    let StaticCacheOutcome::Published { witness, .. } = cache else {
                        continue;
                    };
                    NativeCachePreparation::Publish(*witness)
                } else {
                    NativeCachePreparation::Complete(cache)
                };
                let bounds = ResourceBounds::default();
                let context = precision_fixtures::checked_pass_context(
                    &bounds,
                    PassBudget::resource_declarations(),
                );
                let mut budget = PassBudget::new(&context);
                budget.charge_payload(32).unwrap();
                let (actual, work) = NativeResultMeasure::maximum_length_with_work(
                    &prepared,
                    read,
                    preparation,
                    &measure,
                    &mut budget,
                )
                .unwrap();
                let alternatives: Vec<_> = if publish {
                    outcomes
                        .iter()
                        .filter(|value| matches!(value, StaticCacheOutcome::Published { .. }))
                        .collect()
                } else {
                    vec![cache]
                };
                let mut expected = 0;
                let mut expected_slots = 0;
                let mut expected_scalar_bytes = 0;
                let mut expected_scalar_values = 0;
                for cache in alternatives {
                    for revision in [read, stamp, largest_stamp] {
                        for publication in [
                            PublicationOutcome::Stored { revision },
                            PublicationOutcome::Unchanged { revision },
                            PublicationOutcome::Stale { revision },
                            PublicationOutcome::Excluded { revision },
                        ] {
                            let value = wire::NativeAnalysisResult {
                                namespace_id: prepared.namespace_id.clone(),
                                read_revision: prepared.read_revision.clone().into(),
                                report: prepared.report.clone().into(),
                                publication: NativePublicationMapping::publication(&publication)
                                    .into(),
                                cache: NativePublicationMapping::cache(cache).into(),
                                ..Default::default()
                            };
                            let mut generated_cache = buffa::SizeCache::with_spill_buffer(
                                Vec::with_capacity(work.message_slots),
                            );
                            let protobuf = allocation_counter::measure(|| {
                                buffa::checked_encode_size(buffa::Message::compute_size(
                                    &value,
                                    &mut generated_cache,
                                ))
                                .unwrap();
                            });
                            assert_eq!(
                                protobuf.count_total, 0,
                                "unadmitted generated spill: {cache:?} {publication:?}"
                            );
                            expected_slots = expected_slots.max(generated_cache.reserve());
                            let json = allocation_counter::measure(|| {
                                ResponseEncoding::json_length(&value).unwrap();
                            });
                            expected_scalar_bytes = expected_scalar_bytes.max(json.bytes_total);
                            expected_scalar_values = expected_scalar_values.max(json.count_total);
                            let bytes = match codec {
                                connectrpc::CodecFormat::Proto => {
                                    connectrpc::codec::encode_proto(&value).unwrap()
                                }
                                connectrpc::CodecFormat::Json => {
                                    connectrpc::codec::encode_json(&value).unwrap()
                                }
                                _ => panic!("a case this test does not drive"),
                            };
                            expected = expected.max(bytes.len() as u64);
                        }
                    }
                }
                assert_eq!(actual, expected, "{codec:?} publish={publish} {cache:?}");
                assert_eq!(work.message_slots, expected_slots);
                assert_eq!(work.json_scalar_bytes as u64, expected_scalar_bytes);
                assert_eq!(work.scalar_values as u64, expected_scalar_values);
            }
        }
    }
}

#[test]
fn prospective_measurement_keeps_the_report_borrowed_and_the_original_sibling_charge() {
    use super::super::test_support::bound;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let (read, _) = result_revisions();
    let prepared = PreparedNativeProjection::builder()
        .namespace_id(InputIdentity::of_content(b"large-prospective-namespace").to_string())
        .read_revision(AnalysisRevisionMapping::revision(read))
        .report(wire::AnalyzeStaticResponse {
            producer: "original é\"\\\nreport".repeat(65_536),
            ..Default::default()
        })
        .build();
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let measure = ResponseMeasure::new(
            encoding,
            &wire::RecomputeSelectedAnalysisResponse::default(),
        )
        .unwrap();
        let bounds = ResourceBounds::default();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget
            .charge_payload(
                32 + size_of::<PreparedNativeProjection>()
                    + prepared.namespace_id.capacity()
                    + prepared.report.producer.capacity()
                    + prepared.read_revision.incarnation.capacity()
                    + prepared.read_revision.view.capacity(),
            )
            .unwrap();
        let allocation = allocation_counter::measure(|| {
            NativeResultMeasure::maximum_length_with_work(
                &prepared,
                read,
                NativeCachePreparation::Publish(read.view),
                &measure,
                &mut budget,
            )
            .unwrap();
        });
        assert!(allocation.bytes_max < prepared.report.producer.len() as u64);
        eprintln!(
            "prospective result codec={codec:?} source={} total={} peak={}",
            prepared.report.producer.len(),
            allocation.bytes_total,
            allocation.bytes_max
        );
        let bounds = ResourceBounds::builder().pass_memory_bytes(32).build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        let error = NativeResultMeasure::maximum_length_with_work(
            &prepared,
            read,
            NativeCachePreparation::Publish(read.view),
            &measure,
            &mut budget,
        )
        .unwrap_err();
        let error = crate::ErrorCodes::of(error);
        assert_eq!(
            bound(&error),
            &ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 32,
                attempted: 32 + NativeResultMeasure::CANDIDATE_WORKSPACE_BYTES as u64,
            }
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn complete_result_composition_matches_actual_encoders_for_every_metadata_branch() {
    let (read_revision, published_revision) = result_revisions();
    for length in [0, 1, 127, 128, 16_383, 16_384] {
        let report = wire::AnalyzeStaticResponse {
            producer: "é\"\\\n".repeat(length),
            diagnostics: vec![wire::StaticAnalysisDiagnostic {
                address: u64::MAX,
                ..Default::default()
            }],
            ..Default::default()
        };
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
                let prepared = PreparedNativeProjection::builder()
                    .namespace_id(
                        InputIdentity::of_content(b"complete-result-namespace").to_string(),
                    )
                    .read_revision(AnalysisRevisionMapping::revision(read_revision))
                    .report(report.clone())
                    .build();
                let actual = wire::NativeAnalysisResult {
                    namespace_id: prepared.namespace_id.clone(),
                    read_revision: prepared.read_revision.clone().into(),
                    report: report.clone().into(),
                    publication: NativePublicationMapping::publication(&publication).into(),
                    cache: NativePublicationMapping::cache(&cache).into(),
                    ..Default::default()
                };
                for codec in [
                    connectrpc::CodecFormat::Proto,
                    connectrpc::CodecFormat::Json,
                ] {
                    let encoding = ResponseEncoding::new(codec);
                    let empty = wire::RecomputeSelectedAnalysisResponse::default();
                    let measure = ResponseMeasure::new(encoding, &empty).unwrap();
                    let expected = match codec {
                        connectrpc::CodecFormat::Proto => {
                            connectrpc::codec::encode_proto(&actual).unwrap().len()
                        }
                        connectrpc::CodecFormat::Json => {
                            connectrpc::codec::encode_json(&actual).unwrap().len()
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
                    let mut metadata = actual.clone();
                    metadata.report = wire::AnalyzeStaticResponse::default().into();
                    let expected_metadata = match codec {
                        connectrpc::CodecFormat::Proto => {
                            connectrpc::codec::encode_proto(&metadata).unwrap()
                        }
                        connectrpc::CodecFormat::Json => {
                            connectrpc::codec::encode_json(&metadata).unwrap()
                        }
                        _ => panic!("a case this test does not drive"),
                    };
                    NativeResultMeasure::with_view(
                        &prepared.namespace_id,
                        read_revision,
                        &publication,
                        &cache,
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
                            assert_eq!(bytes, expected_metadata);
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
                    let measured = NativeResultMeasure::length(
                        &prepared,
                        read_revision,
                        &publication,
                        &cache,
                        &measure,
                        &mut budget,
                    )
                    .unwrap();
                    assert_eq!(
                        measured, expected as u64,
                        "codec={codec:?} bytes={length} publication={publication:?} cache={cache:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn complete_result_measurement_keeps_the_original_large_report_borrowed() {
    let (read_revision, published_revision) = result_revisions();
    let publication = PublicationOutcome::Stored {
        revision: published_revision,
    };
    let witness = InputIdentity::of_content(b"large-result-cache");
    let cache = StaticCacheOutcome::Published {
        witness,
        outcome: precision_journal::CacheWriteOutcome::Stored,
    };
    let prepared = PreparedNativeProjection::builder()
        .namespace_id(InputIdentity::of_content(b"large-result-namespace").to_string())
        .read_revision(AnalysisRevisionMapping::revision(read_revision))
        .report(wire::AnalyzeStaticResponse {
            producer: "é\"\\\n".repeat(65_536),
            ..Default::default()
        })
        .build();
    let box_bytes = size_of::<annotation::AnalysisRevisionView<'_>>() * 2
        + size_of::<wire::AnalyzeStaticResponseView<'_>>()
        + size_of::<wire::NativePublicationOutcomeView<'_>>()
        + size_of::<wire::NativeReportCacheOutcomeView<'_>>()
        + size_of::<wire::NativePublishedReportView<'_>>()
        + size_of::<wire::NativeCacheWriteOutcomeView<'_>>();
    for codec in [
        connectrpc::CodecFormat::Proto,
        connectrpc::CodecFormat::Json,
    ] {
        let encoding = ResponseEncoding::new(codec);
        let measure = ResponseMeasure::new(
            encoding,
            &wire::RecomputeSelectedAnalysisResponse::default(),
        )
        .unwrap();
        let bounds = ResourceBounds::default();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget
            .charge_payload(
                32 + size_of::<PreparedNativeProjection>()
                    + prepared.report.producer.capacity()
                    + prepared.namespace_id.capacity()
                    + prepared.read_revision.incarnation.capacity()
                    + prepared.read_revision.view.capacity(),
            )
            .unwrap();
        let mut measured = None;
        let allocation = allocation_counter::measure(|| {
            measured = Some(
                NativeResultMeasure::length(
                    &prepared,
                    read_revision,
                    &publication,
                    &cache,
                    &measure,
                    &mut budget,
                )
                .unwrap(),
            );
        });
        let json = encoding.is_json();
        let scalar_bytes = [7_u64, u64::MAX, u64::MAX, 11]
            .iter()
            .map(|value| value.to_string().len())
            .sum::<usize>();
        let measured_bytes = box_bytes
            + if json {
                scalar_bytes
            } else {
                7 * size_of::<u32>()
            };
        assert_eq!(allocation.count_total, if json { 11 } else { 8 });
        assert_eq!(allocation.bytes_total, measured_bytes as u64);
        assert_eq!(
            allocation.bytes_max,
            (box_bytes
                + if json {
                    u64::MAX.to_string().len()
                } else {
                    7 * size_of::<u32>()
                }) as u64
        );
        assert!(measured.unwrap() > prepared.report.producer.len() as u64);
        eprintln!(
            "complete result codec={codec:?} source={} allocations={} total={} peak={}",
            prepared.report.producer.len(),
            allocation.count_total,
            allocation.bytes_total,
            allocation.bytes_max
        );
    }
}
