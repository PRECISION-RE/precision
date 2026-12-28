use super::super::test_support::cache_outcomes;
use super::NativePublicationMapping;
use precision_binary_model::InputIdentity;
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::survives;
use precision_journal::{AnalysisRevision, CacheWriteOutcome, PublicationOutcome, Sequence};
use precision_operations::{ProviderRole, StaticCacheOutcome};
use precision_reproducibility::UncachedReason;
use protovalidate_buffa::Validate;
use serde_json::json;

#[test]
fn scoped_cache_views_preserve_every_complete_outcome_and_admitted_encoding_work() {
    use crate::mapping::response::ResponseEncoding;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;
    for outcome in cache_outcomes() {
        let owned = NativePublicationMapping::cache(&outcome);
        let (boxes, boxed_bytes, slots) = match &outcome {
            StaticCacheOutcome::Hit { .. } => (0, 0, 0),
            StaticCacheOutcome::Published { .. } => (
                2,
                size_of::<precision_contract::precision::analysis::v1::NativePublishedReportView<'_>>(
                ) + size_of::<
                    precision_contract::precision::analysis::v1::NativeCacheWriteOutcomeView<'_>,
                >(),
                2,
            ),
            StaticCacheOutcome::Uncached { .. } => (
                1,
                size_of::<precision_contract::precision::analysis::v1::NativeUncachedReportView<'_>>(
                ),
                1,
            ),
        };
        for codec in [
            connectrpc::CodecFormat::Proto,
            connectrpc::CodecFormat::Json,
        ] {
            let expected = match codec {
                connectrpc::CodecFormat::Proto => connectrpc::codec::encode_proto(&owned).unwrap(),
                connectrpc::CodecFormat::Json => connectrpc::codec::encode_json(&owned).unwrap(),
                _ => panic!("a case this test does not drive"),
            };
            let bounds = ResourceBounds::default();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut budget = PassBudget::new(&context);
            budget.charge_payload(32).unwrap();
            let encoding = ResponseEncoding::new(codec);
            let mut cache = buffa::SizeCache::new();
            let mut work = super::ReportEncodingWork::default();
            let allocation = allocation_counter::measure(|| {
                NativePublicationMapping::with_cache_view(
                    &outcome,
                    &mut budget,
                    &mut work,
                    |view, budget, _| {
                        budget
                            .charge_payload(encoding.state_bytes())
                            .map_err(precision_operations::NativeProducerError::from)?;
                        assert_eq!(
                            encoding.view_length(&view, &mut cache).unwrap(),
                            expected.len() as u64
                        );
                        Ok(())
                    },
                )
                .unwrap();
            });
            assert_eq!(allocation.count_total, boxes);
            assert_eq!(allocation.bytes_total, boxed_bytes as u64);
            assert_eq!(allocation.bytes_max, boxed_bytes as u64);
            assert_eq!(work.message_slots, slots);
            assert_eq!(work.json_scalar_bytes, 0);
            NativePublicationMapping::with_cache_view(
                &outcome,
                &mut budget,
                &mut super::ReportEncodingWork::default(),
                |view, budget, work| {
                    let actual: bytes::Bytes = match codec {
                        connectrpc::CodecFormat::Proto => {
                            buffa::ViewEncode::try_encode_to_vec(&view).unwrap().into()
                        }
                        connectrpc::CodecFormat::Json => {
                            connectrpc::codec::encode_json(&view).unwrap()
                        }
                        _ => panic!("a case this test does not drive"),
                    };
                    assert_eq!(actual, expected);
                    let mut independent_cache = buffa::SizeCache::new();
                    buffa::checked_encode_size(buffa::ViewEncode::compute_size(
                        &view,
                        &mut independent_cache,
                    ))
                    .unwrap();
                    assert_eq!(independent_cache.reserve(), slots);
                    assert_eq!(
                        std::mem::take(work)
                            .view_length(&view, encoding, budget)
                            .unwrap(),
                        expected.len() as u64
                    );
                    Ok(())
                },
            )
            .unwrap();
        }
    }
}

#[test]
fn every_cache_view_admits_its_actual_live_boxes_and_identity_buffers_before_callback() {
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::{cell::Cell, error::Error};
    for outcome in cache_outcomes() {
        let exact = 32 + NativePublicationMapping::cache_view_workspace(&outcome);
        for limit in [exact - 1, exact] {
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(limit as u64)
                .build();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut budget = PassBudget::new(&context);
            budget.charge_payload(32).unwrap();
            let reached = Cell::new(false);
            let result = NativePublicationMapping::with_cache_view(
                &outcome,
                &mut budget,
                &mut super::ReportEncodingWork::default(),
                |_, _, _| {
                    reached.set(true);
                    Ok(())
                },
            );
            if limit < exact {
                let failure = result.unwrap_err();
                let mut cause = &failure as &dyn Error;
                let bound = loop {
                    if let Some(bound) = cause.downcast_ref::<ResourceBoundError>() {
                        break bound;
                    }
                    cause = cause.source().unwrap();
                };
                assert_eq!(
                    bound,
                    &ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: limit as u64,
                        attempted: exact as u64
                    }
                );
                assert!(!reached.get());
            } else {
                result.unwrap();
                assert!(reached.get());
                assert!(
                    matches!(budget.charge_payload(1), Err(precision_pass_host::PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })) if actual == exact as u64 && attempted == exact as u64 + 1)
                );
            }
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn scoped_publication_views_preserve_all_original_branches_without_identity_copies() {
    use crate::mapping::response::ResponseEncoding;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::ResourceBounds;
    for (canonical, derived) in [(0, 0), (0, u64::MAX), (u64::MAX, 0), (u64::MAX, u64::MAX)] {
        let revision = AnalysisRevision::builder()
            .canonical(Sequence::new(canonical))
            .incarnation(InputIdentity::of_content(b"scoped-publication-store"))
            .derived(Sequence::new(derived))
            .view(InputIdentity::of_content(b"scoped-publication-view"))
            .build();
        for outcome in [
            PublicationOutcome::Stored { revision },
            PublicationOutcome::Unchanged { revision },
            PublicationOutcome::Stale { revision },
            PublicationOutcome::Excluded { revision },
        ] {
            let owned = NativePublicationMapping::publication(&outcome);
            for codec in [
                connectrpc::CodecFormat::Proto,
                connectrpc::CodecFormat::Json,
            ] {
                let expected = match codec {
                    connectrpc::CodecFormat::Proto => {
                        connectrpc::codec::encode_proto(&owned).unwrap()
                    }
                    connectrpc::CodecFormat::Json => {
                        connectrpc::codec::encode_json(&owned).unwrap()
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
                let scalar_count = if matches!(codec, connectrpc::CodecFormat::Json) {
                    usize::from(canonical != 0) + usize::from(derived != 0)
                } else {
                    0
                };
                let scalar_bytes = scalar_count * u64::MAX.to_string().len();
                let encoding = ResponseEncoding::new(codec);
                let mut cache = buffa::SizeCache::new();
                let mut work = super::ReportEncodingWork::default();
                let allocation = allocation_counter::measure(|| {
                    NativePublicationMapping::with_view(
                        &outcome,
                        &mut budget,
                        &mut work,
                        |view, budget, _| {
                            budget
                                .charge_payload(scalar_bytes + encoding.state_bytes())
                                .map_err(precision_operations::NativeProducerError::from)?;
                            assert_eq!(
                                encoding.view_length(&view, &mut cache).unwrap(),
                                expected.len() as u64
                            );
                            Ok(())
                        },
                    )
                    .unwrap();
                });
                let boxed = size_of::<
                    precision_contract::precision::annotation::v1::AnalysisRevisionView<'_>,
                >() as u64;
                assert_eq!(allocation.count_total, 1 + scalar_count as u64);
                assert_eq!(allocation.bytes_total, boxed + scalar_bytes as u64);
                assert_eq!(
                    allocation.bytes_max,
                    boxed
                        + if scalar_count == 0 {
                            0
                        } else {
                            u64::MAX.to_string().len() as u64
                        }
                );
                assert_eq!(
                    cache.reserve(),
                    if encoding.is_json() {
                        0
                    } else {
                        work.message_slots
                    }
                );
                assert_eq!(
                    work.json_scalar_bytes,
                    (usize::from(canonical != 0) + usize::from(derived != 0))
                        * u64::MAX.to_string().len()
                );
                let mut oracle_work = super::ReportEncodingWork::default();
                let mut actual_slots = 0;
                let mut counted_slots = 0;
                NativePublicationMapping::with_view(
                    &outcome,
                    &mut budget,
                    &mut oracle_work,
                    |view, budget, work| {
                        let actual: bytes::Bytes = match codec {
                            connectrpc::CodecFormat::Proto => {
                                buffa::ViewEncode::try_encode_to_vec(&view).unwrap().into()
                            }
                            connectrpc::CodecFormat::Json => {
                                connectrpc::codec::encode_json(&view).unwrap()
                            }
                            _ => panic!("a case this test does not drive"),
                        };
                        assert_eq!(actual, expected);
                        let mut oracle_cache = buffa::SizeCache::new();
                        buffa::checked_encode_size(buffa::ViewEncode::compute_size(
                            &view,
                            &mut oracle_cache,
                        ))
                        .unwrap();
                        actual_slots = oracle_cache.reserve();
                        counted_slots = work.message_slots;
                        assert_eq!(
                            std::mem::take(work)
                                .view_length(&view, encoding, budget)
                                .unwrap(),
                            expected.len() as u64
                        );
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(actual_slots, counted_slots);
            }
        }
    }
}

#[test]
fn publication_view_admits_its_box_and_live_identity_buffers_before_callback() {
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::{cell::Cell, error::Error};
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::new(7))
        .incarnation(InputIdentity::of_content(b"view-budget-store"))
        .derived(Sequence::new(11))
        .view(InputIdentity::of_content(b"view-budget-view"))
        .build();
    let exact = 32 + NativePublicationMapping::VIEW_WORKSPACE_BYTES;
    for limit in [exact - 1, exact] {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(limit as u64)
            .build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        let reached = Cell::new(false);
        let mut work = super::ReportEncodingWork::default();
        let result = NativePublicationMapping::with_view(
            &PublicationOutcome::Stored { revision },
            &mut budget,
            &mut work,
            |_, _, _| {
                reached.set(true);
                Ok(())
            },
        );
        if limit == exact - 1 {
            let failure = result.unwrap_err();
            let mut cause = &failure as &dyn Error;
            let bound = loop {
                if let Some(bound) = cause.downcast_ref::<ResourceBoundError>() {
                    break bound;
                }
                cause = cause.source().unwrap();
            };
            assert_eq!(
                bound,
                &ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: limit as u64,
                    attempted: exact as u64
                }
            );
            assert!(!reached.get());
        } else {
            result.unwrap();
            assert!(reached.get());
            assert!(
                matches!(budget.charge_payload(1), Err(precision_pass_host::PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted })) if actual == exact as u64 && attempted == exact as u64 + 1)
            );
        }
    }
}

#[test]
fn every_publication_outcome_retains_the_complete_original_revision() {
    for (canonical, derived) in [(0, u64::MAX), (u64::MAX, 0)] {
        let revision = AnalysisRevision::builder()
            .canonical(Sequence::new(canonical))
            .incarnation(InputIdentity::of_content(b"publication-store"))
            .derived(Sequence::new(derived))
            .view(InputIdentity::of_content(b"publication-view"))
            .build();
        let mut expected_revision = json!({
            "incarnation":revision.incarnation.to_string(),
            "view":revision.view.to_string()
        });
        if canonical != 0 {
            expected_revision["canonical"] = json!(canonical.to_string());
        }
        if derived != 0 {
            expected_revision["derived"] = json!(derived.to_string());
        }
        for (outcome, field) in [
            (PublicationOutcome::Stored { revision }, "stored"),
            (PublicationOutcome::Unchanged { revision }, "unchanged"),
            (PublicationOutcome::Stale { revision }, "stale"),
            (PublicationOutcome::Excluded { revision }, "excluded"),
        ] {
            let projected = NativePublicationMapping::publication(&outcome);
            projected.validate().unwrap();
            survives(&projected);
            assert_eq!(
                serde_json::to_value(projected).unwrap(),
                json!({field:expected_revision})
            );
        }
    }
}

#[test]
fn a_stale_incarnation_names_the_catalogue_the_report_must_be_produced_from() {
    let current = InputIdentity::of_content(b"rebuilt-catalogue");
    let projected =
        NativePublicationMapping::cache_write(CacheWriteOutcome::StaleIncarnation { current });
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(
        serde_json::to_value(projected).unwrap(),
        json!({"staleIncarnation": current.to_string()})
    );
}

#[test]
fn candidate_view_changed_requires_true_presence() {
    let projected = wire::NativeCacheWriteOutcome {
        outcome: Some(wire::native_cache_write_outcome::Outcome::CandidateViewChanged(false)),
        ..Default::default()
    };
    assert!(projected.validate().is_err());
}

#[test]
fn cache_hits_and_published_witnesses_are_digests_and_the_writes_keep_their_meaning() {
    let witness = InputIdentity::of_content(b"no-return-witness");
    let (_, current_revision) = super::super::test_support::result_revisions();
    let projected = NativePublicationMapping::cache(&StaticCacheOutcome::Hit { witness });
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(
        serde_json::to_value(projected).unwrap(),
        json!({"hit": witness.to_string()})
    );
    for (outcome, expected) in [
        (CacheWriteOutcome::Stored, json!({"stored":true})),
        (CacheWriteOutcome::Unchanged, json!({"unchanged":true})),
        (
            CacheWriteOutcome::StaleIncarnation { current: witness },
            json!({"staleIncarnation": witness.to_string()}),
        ),
        (
            CacheWriteOutcome::CandidateViewChanged {
                current: current_revision,
            },
            json!({"candidateViewChanged":true}),
        ),
    ] {
        let projected =
            NativePublicationMapping::cache(&StaticCacheOutcome::Published { witness, outcome });
        projected.validate().unwrap();
        survives(&projected);
        assert_eq!(
            serde_json::to_value(projected).unwrap(),
            json!({"published":{"outcome":expected,"witness":witness.to_string()}})
        );
    }
}

#[test]
fn every_uncached_provider_role_keeps_each_exact_refusal() {
    for (provider, role) in [
        (ProviderRole::LoadOrigin, "NATIVE_PROVIDER_ROLE_LOAD_ORIGIN"),
        (
            ProviderRole::PrimaryDecoder,
            "NATIVE_PROVIDER_ROLE_PRIMARY_DECODER",
        ),
        (ProviderRole::Metadata, "NATIVE_PROVIDER_ROLE_METADATA"),
        (
            ProviderRole::NativeAnalysis,
            "NATIVE_PROVIDER_ROLE_NATIVE_ANALYSIS",
        ),
    ] {
        for (cause, reason) in [
            (
                UncachedReason::UnknownProvider,
                "NATIVE_UNCACHED_REASON_UNKNOWN_PROVIDER",
            ),
            (
                UncachedReason::MutableConfiguration,
                "NATIVE_UNCACHED_REASON_MUTABLE_CONFIGURATION",
            ),
            (
                UncachedReason::MissingArtifact,
                "NATIVE_UNCACHED_REASON_MISSING_ARTIFACT",
            ),
            (
                UncachedReason::UnidentifiedExternalInput,
                "NATIVE_UNCACHED_REASON_UNIDENTIFIED_EXTERNAL_INPUT",
            ),
        ] {
            let projected =
                NativePublicationMapping::cache(&StaticCacheOutcome::Uncached { provider, cause });
            projected.validate().unwrap();
            survives(&projected);
            assert_eq!(
                serde_json::to_value(projected).unwrap(),
                json!({"uncached":{"provider":role,"cause":reason}})
            );
        }
    }
}
