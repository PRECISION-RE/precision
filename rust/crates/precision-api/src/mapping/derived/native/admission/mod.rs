mod budget_writer;
mod listing_claims;
mod listing_evidence;
mod listing_headers;
mod listing_types;
mod native_refusal_reservation;
mod prepared_native_refusal;
mod reserved_string_writer;

pub(super) use native_refusal_reservation::NativeRefusalReservation;
pub(super) use prepared_native_refusal::PreparedNativeRefusal;

use crate::ErrorCodes;
#[cfg(test)]
use connectrpc::ConnectError;
use precision_clock::Clock;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::{InvocationState, NativeProducerError, OperationError};
use precision_pass_host::{Deadline, PassContext};
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner};
use serde::Serialize;
use std::sync::Arc;

/// Complete conservative logical admission before native response copying.
pub(super) struct NativeProjectionAdmission;

impl NativeProjectionAdmission {
    fn storage<Wire>(budget: &mut PassBudget<'_>) -> Result<(), OperationError> {
        budget.charge_storage::<Wire>(0).map_err(Self::stopped)
    }

    fn text(text: &str, budget: &mut PassBudget<'_>) -> Result<(), OperationError> {
        budget
            .charge_storage::<String>(text.len())
            .map_err(Self::stopped)
    }
    pub(super) fn context(bounds: &ResourceBounds, clock: Arc<dyn Clock>) -> PassContext {
        Self::owned_context(bounds, clock).1
    }

    pub(super) fn owned_context(
        bounds: &ResourceBounds,
        clock: Arc<dyn Clock>,
    ) -> (ResourceRunOwner, PassContext) {
        let mut declarations = PassBudget::resource_declarations();
        for bound in [
            ResourceBound::PassTimeBudget,
            ResourceBound::ProjectRecordSize,
        ] {
            declarations.declare(bound, BoundRole::Attestation);
        }
        let owner = ResourceRunOwner::builder()
            .bounds(bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(clock, bounds.pass_time_budget()))
            .build();
        (owner, context)
    }

    #[cfg(test)]
    pub(super) fn with_budget<T>(
        bounds: &ResourceBounds,
        project: impl FnOnce(&mut PassBudget<'_>) -> Result<T, OperationError>,
    ) -> Result<T, ConnectError> {
        Self::with_owner_budget(bounds, |budget, _owner| project(budget))
    }

    #[cfg(test)]
    pub(super) fn with_owner_budget<T>(
        bounds: &ResourceBounds,
        project: impl FnOnce(&mut PassBudget<'_>, &ResourceRunOwner) -> Result<T, OperationError>,
    ) -> Result<T, ConnectError> {
        let (owner, context) = Self::owned_context(bounds, Arc::new(precision_clock::SystemClock));
        let mut budget = PassBudget::new(&context);
        let projected = project(&mut budget, &owner).map_err(ErrorCodes::of)?;
        budget
            .checkpoint()
            .map_err(|cause| ErrorCodes::of(NativeProducerError::from(cause).into()))?;
        context
            .resources()
            .validate_publication()
            .map_err(PassStop::from)
            .map_err(|cause| ErrorCodes::of(NativeProducerError::from(cause).into()))?;
        Ok(projected)
    }

    fn stopped(cause: PassStop) -> OperationError {
        NativeProducerError::from(cause).into()
    }

    /// Charges entry count and pass memory, and applies the project record bound.
    fn record<Wire>(
        original: &impl Serialize,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget.charge::<Wire>(0).map_err(Self::stopped)?;
        let mut writer = budget_writer::BudgetWriter::new(budget);
        let encoded = serde_json::to_writer(&mut writer, original);
        Self::settle(writer.failure, encoded)
    }

    fn settle(
        failure: Option<PassStop>,
        encoded: serde_json::Result<()>,
    ) -> Result<(), OperationError> {
        if let Some(cause) = failure {
            return Err(Self::stopped(cause));
        }
        encoded.map_err(|cause| Self::stopped(PassStop::failed(cause)))
    }

    pub(super) fn caller<Wire>(
        initiated_by: &precision_attribution::TrackedAttribution,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::record::<Wire>(initiated_by, budget)?;
        Self::record::<precision_contract::precision::annotation::v1::TrackedAttribution>(
            initiated_by,
            budget,
        )
    }

    #[cfg(test)]
    fn refusal(error: &OperationError, budget: &mut PassBudget<'_>) -> Result<(), OperationError> {
        use std::fmt::Write as _;
        Self::record::<wire::NativeOperationRefusal>(&ErrorCodes::code(error).as_str(), budget)?;
        let mut writer = budget_writer::BudgetWriter::new(budget);
        let formatted = write!(writer, "{}", ErrorCodes::diagnostic(error));
        if let Some(cause) = writer.failure {
            return Err(Self::stopped(cause));
        }
        formatted.map_err(|cause| NativeProducerError::DiagnosticFormat(cause).into())
    }

    /// Invocation listing storage and public text beside the retained source page.
    pub(super) fn invocation_page(
        observations: &[precision_operations::InvocationObservation],
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        for observation in observations {
            Self::storage::<wire::NativeInvocationObservation>(budget)?;
            Self::display(observation.namespace.identity(), budget)?;
            Self::revision(observation.revision, budget)?;
            Self::storage::<wire::NativeInvocationState>(budget)?;
            match &observation.state {
                InvocationState::Reconstructing | InvocationState::Invoking => {}
                InvocationState::Refused { cause } => {
                    Self::storage::<wire::NativeOperationRefusal>(budget)?;
                    Self::text(ErrorCodes::code(cause).as_str(), budget)?;
                    Self::display(ErrorCodes::diagnostic(cause), budget)?;
                    if let Some(capacity) =
                        super::response_capacity_mapping::NativeResponseCapacityMapping::source(
                            cause,
                        )
                    {
                        Self::display(capacity.namespace.identity(), budget)?;
                    }
                }
                InvocationState::Completed { outcome } => {
                    Self::storage::<wire::NativePublicationOutcome>(budget)?;
                    let (precision_journal::PublicationOutcome::Stored { revision }
                    | precision_journal::PublicationOutcome::Unchanged { revision }
                    | precision_journal::PublicationOutcome::Stale { revision }
                    | precision_journal::PublicationOutcome::Excluded { revision }) = outcome;
                    Self::revision(*revision, budget)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn prepared(
        prepared: &precision_operations::PreparedNativeAnalysis<'_>,
        decoder: &str,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        let capacity_revision =
            super::super::AnalysisRevisionMapping::completion_capacity(prepared.read_revision);
        // Capacity reservation with the longest publication tag, never an execution proof.
        let publication_capacity = precision_journal::PublicationOutcome::Unchanged {
            revision: capacity_revision,
        };
        Self::record::<wire::NativeAnalysisResult>(
            &(
                prepared.input,
                prepared.namespace,
                prepared.read_revision,
                publication_capacity,
            ),
            budget,
        )?;
        Self::record::<String>(&decoder, budget)?;
        budget
            .charge::<wire::NativePublicationOutcome>(0)
            .map_err(Self::stopped)?;
        for _ in [prepared.read_revision, capacity_revision] {
            budget
                .charge::<precision_contract::precision::annotation::v1::AnalysisRevision>(0)
                .map_err(Self::stopped)?;
        }
        match prepared.cache {
            precision_operations::NativeCachePreparation::Complete(outcome) => {
                Self::cache(outcome, budget)?;
            }
            precision_operations::NativeCachePreparation::Publish(_) => {
                budget
                    .charge::<wire::NativeReportCacheOutcome>(0)
                    .map_err(Self::stopped)?;
                Self::published_cache(budget)?;
                Self::record::<precision_contract::precision::annotation::v1::AnalysisRevision>(
                    &capacity_revision,
                    budget,
                )?;
            }
        }
        precision_static_analysis::charge_retained_report(prepared.report, &[], budget)
            .map_err(Self::stopped)
    }

    pub(super) fn recompute_item(
        namespace: precision_claims::NamespaceId,
        observed: precision_journal::AnalysisRevision,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::record::<wire::NativeRecomputeResult>(
            &(
                namespace,
                super::super::AnalysisRevisionMapping::completion_capacity(observed),
            ),
            budget,
        )?;
        budget
            .charge::<precision_contract::precision::annotation::v1::AnalysisRevision>(0)
            .map_err(Self::stopped)
    }

    fn published_cache(budget: &mut PassBudget<'_>) -> Result<(), OperationError> {
        budget
            .charge::<wire::NativePublishedReport>(0)
            .and_then(|()| budget.charge::<wire::NativeCacheWriteOutcome>(0))
            .map_err(Self::stopped)
    }

    fn cache(
        outcome: &precision_operations::StaticCacheOutcome,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge::<wire::NativeReportCacheOutcome>(0)
            .map_err(Self::stopped)?;
        match outcome {
            precision_operations::StaticCacheOutcome::Hit { .. } => {}
            precision_operations::StaticCacheOutcome::Uncached { .. } => {
                budget
                    .charge::<wire::NativeUncachedReport>(0)
                    .map_err(Self::stopped)?;
            }
            precision_operations::StaticCacheOutcome::Published { outcome, .. } => {
                Self::published_cache(budget)?;
                match outcome {
                    precision_journal::CacheWriteOutcome::StaleIncarnation { current } => {
                        Self::record::<wire::NativeCacheWriteOutcome>(
                            &current.to_string(),
                            budget,
                        )?;
                    }
                    precision_journal::CacheWriteOutcome::Stored
                    | precision_journal::CacheWriteOutcome::Unchanged
                    | precision_journal::CacheWriteOutcome::CandidateViewChanged { .. } => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{bound, long_public_refusal};
    use super::*;
    use connectrpc::ErrorCode;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::cell::Cell;

    #[test]
    fn record_refusal_retains_the_exact_streaming_size_cause_before_projection() {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(1)
            .build();
        let copied = Cell::new(false);
        let error = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::record::<wire::NativeResourceLimit>(&"oversized", budget)?;
            copied.set(true);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceExhausted);
        let ResourceBoundError::LimitReached {
            bound: actual,
            limit,
            attempted,
        } = bound(&error)
        else {
            panic!("actual record limit must be retained");
        };
        assert_eq!(*actual, ResourceBound::ProjectRecordSize);
        assert_eq!(*limit, 1);
        assert!(*attempted > *limit);
        assert!(!copied.get());
    }

    #[test]
    fn cumulative_payload_refusal_and_lifted_bounds_preserve_the_complete_source() {
        let source = "x".repeat(512);
        let mut limits = Vec::new();
        for memory in [1024, 65536] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(memory).build();
            let first_admitted = Cell::new(false);
            let result = NativeProjectionAdmission::with_budget(&bounds, |budget| {
                NativeProjectionAdmission::record::<wire::NativeResourceLimit>(&source, budget)?;
                first_admitted.set(true);
                NativeProjectionAdmission::record::<wire::NativeResourceLimit>(&source, budget)?;
                Ok(source.clone())
            });
            assert!(first_admitted.get());
            if memory == 1024 {
                let error = result.unwrap_err();
                assert_eq!(error.code, ErrorCode::ResourceExhausted);
                assert!(matches!(
                    bound(&error),
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: 1024,
                        ..
                    }
                ));
            } else {
                assert_eq!(result.unwrap(), source);
                limits.push(memory);
            }
        }
        assert_eq!(limits, [65536]);
    }

    fn revision() -> precision_journal::AnalysisRevision {
        use precision_binary_model::InputIdentity;
        use precision_journal::{AnalysisRevision, Sequence};
        AnalysisRevision::builder()
            .canonical(Sequence::NONE)
            .derived(Sequence::NONE)
            .incarnation(InputIdentity::of_content(b"store"))
            .view(InputIdentity::of_content(b"view"))
            .build()
    }

    #[test]
    fn prepublication_capacity_covers_every_outcome_and_full_width_counter() {
        use precision_journal::{AnalysisRevision, PublicationOutcome, Sequence};
        let original = revision();
        let capacity = super::super::super::AnalysisRevisionMapping::completion_capacity(original);
        let maximum = serde_json::to_vec(&PublicationOutcome::Unchanged { revision: capacity })
            .unwrap()
            .len();
        for canonical in [0, u64::MAX] {
            for derived in [0, u64::MAX] {
                let observed = AnalysisRevision::builder()
                    .canonical(Sequence::new(canonical))
                    .derived(Sequence::new(derived))
                    .incarnation(original.incarnation)
                    .view(precision_binary_model::InputIdentity::of_content(
                        b"actual completed view",
                    ))
                    .build();
                for outcome in [
                    PublicationOutcome::Stored { revision: observed },
                    PublicationOutcome::Unchanged { revision: observed },
                    PublicationOutcome::Stale { revision: observed },
                    PublicationOutcome::Excluded { revision: observed },
                ] {
                    assert!(serde_json::to_vec(&outcome).unwrap().len() <= maximum);
                }
            }
        }
    }

    #[test]
    fn refusal_stream_is_admitted_before_copy_and_lifted_bounds_keep_every_cause() {
        let original = long_public_refusal();
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(1024)
            .build();
        let copied = Cell::new(false);
        let error = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::refusal(&original, budget)?;
            copied.set(true);
            Ok(super::super::NativeAnalysisMapping::refusal(&original))
        })
        .unwrap_err();
        assert!(!copied.get());
        assert_eq!(error.code, ErrorCode::ResourceExhausted);
        assert!(matches!(
            bound(&error),
            ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordSize,
                limit: 1024,
                ..
            }
        ));
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(65536)
            .build();
        let projected = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::refusal(&original, budget)?;
            Ok(super::super::NativeAnalysisMapping::refusal(&original))
        })
        .unwrap();
        assert_eq!(projected.code, "not_found");
        assert_eq!(projected.message, ErrorCodes::public_message(&original));
        assert!(projected.message.contains("complete source detail"));
    }

    #[test]
    fn global_and_per_item_recompute_refusals_are_not_omitted_from_admission() {
        use precision_binary_model::InputIdentity;
        use precision_claims::NamespaceId;
        use precision_operations::{RecomputeFailure, RecomputeResult};
        let item = RecomputeResult::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"namespace")))
            .observed_revision(revision())
            .outcome(Err(std::sync::Arc::new(long_public_refusal())))
            .build();
        let global = RecomputeFailure::builder()
            .cause(Box::new(long_public_refusal()).into())
            .completed(Vec::new())
            .build();
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(1024)
            .build();
        for outcomes in [Ok(vec![item]), Err(global)] {
            let copied = Cell::new(false);
            let error = NativeProjectionAdmission::with_owner_budget(&bounds, |budget, owner| {
                let original: &OperationError = match &outcomes {
                    Ok(results) => results[0].outcome.as_ref().unwrap_err(),
                    Err(failure) => &failure.cause,
                };
                NativeRefusalReservation::reserve(budget)?.project(original, owner)?;
                copied.set(true);
                Ok(())
            })
            .unwrap_err();
            assert!(!copied.get());
            assert_eq!(error.code, ErrorCode::ResourceExhausted);
            assert!(matches!(
                bound(&error),
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::ProjectRecordSize,
                    limit: 1024,
                    ..
                }
            ));
        }
    }

    #[test]
    fn internal_diagnostic_admission_masks_the_private_chain_before_streaming() {
        let original = OperationError::State {
            path: std::path::PathBuf::from("private-state-path".repeat(1024)),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "private cause"),
        };
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(256)
            .build();
        let projected = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::refusal(&original, budget)?;
            Ok(super::super::NativeAnalysisMapping::refusal(&original))
        })
        .unwrap();
        assert_eq!(projected.code, "internal");
        assert_eq!(projected.message, ErrorCodes::public_message(&original));
        assert!(!projected.message.contains("private"));
    }

    #[test]
    fn invocation_refusal_text_is_admitted_with_its_original_observation() {
        let observations = refused_invocations();
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(1024)
            .project_record_size_bytes(1)
            .build();
        let error = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::invocation_page(&observations, budget)
        })
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceExhausted);
        assert!(matches!(
            bound(&error),
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 1024,
                ..
            }
        ));
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(65536)
            .project_record_size_bytes(1)
            .build();
        NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::invocation_page(&observations, budget)
        })
        .unwrap();
        let projected = super::super::NativeListingMapping::invocations_response(
            observations
                .iter()
                .map(super::super::NativeListingMapping::invocation)
                .collect(),
            Vec::new(),
            String::new(),
        );
        let Some(wire::native_invocation_state::State::Refused(refusal)) =
            &projected.invocations[0].state.state
        else {
            panic!("refusal state must be retained")
        };
        let InvocationState::Refused { cause } = &observations[0].state else {
            panic!("original refusal state must be retained")
        };
        assert_eq!(refusal.message, ErrorCodes::public_message(cause));
    }

    fn refused_invocations() -> Vec<precision_operations::InvocationObservation> {
        use precision_binary_model::InputIdentity;
        use precision_claims::NamespaceId;
        use precision_operations::InvocationObservation;
        let revision = revision();
        vec![
            InvocationObservation::builder()
                .namespace(NamespaceId::new(InputIdentity::of_content(b"namespace")))
                .revision(revision)
                .state(InvocationState::Refused {
                    cause: std::sync::Arc::new(long_public_refusal()),
                })
                .build(),
        ]
    }

    #[test]
    fn invocation_refusals_use_the_complete_codec_response_bound() {
        use crate::mapping::{NativeListingMapping, PageFitter, ResponseEncoding};
        use connectrpc::CodecFormat;
        let observations = refused_invocations();
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(1)
            .build();
        for codec in [CodecFormat::Proto, CodecFormat::Json] {
            let context = NativeProjectionAdmission::context(
                &bounds,
                Arc::new(precision_clock::ManualClock::new()),
            );
            let mut budget = PassBudget::new(&context);
            let original = NativeListingMapping::invocations_response(
                observations
                    .iter()
                    .map(NativeListingMapping::invocation)
                    .collect(),
                Vec::new(),
                String::new(),
            );
            let original_bytes = match codec {
                CodecFormat::Proto => connectrpc::codec::encode_proto(&original).unwrap(),
                CodecFormat::Json => connectrpc::codec::encode_json(&original).unwrap(),
                _ => panic!("unsupported fixture codec"),
            };
            let response = PageFitter {
                limit: 1000,
                cap: 300,
                encoding: ResponseEncoding::new(codec),
                item_field: "invocations",
            }
            .fit_with_budget(
                &observations,
                &(),
                |observation, budget| {
                    NativeProjectionAdmission::invocation_page(
                        std::slice::from_ref(observation),
                        budget,
                    )
                    .map_err(ErrorCodes::of)?;
                    Ok(NativeListingMapping::invocation(observation))
                },
                |observation| observation.namespace.identity(),
                NativeListingMapping::invocations_response,
                &mut budget,
            )
            .unwrap();
            assert_eq!(
                response.invocations,
                [] as [wire::NativeInvocationObservation; 0]
            );
            assert_eq!(response.refusals.len(), 1);
            assert_eq!(
                response.refusals[0].bound,
                ResourceBound::ApiResponseSize.name()
            );
            assert_eq!(
                response.refusals[0].attempted,
                u64::try_from(original_bytes.len()).unwrap()
            );
            let bytes = match codec {
                CodecFormat::Proto => connectrpc::codec::encode_proto(&response).unwrap(),
                CodecFormat::Json => connectrpc::codec::encode_json(&response).unwrap(),
                _ => panic!("unsupported fixture codec"),
            };
            assert!(bytes.len() <= 300);
            assert_eq!(response.next_page_token, "");
        }
    }

    #[test]
    fn caller_storage_is_admitted_before_retained_attribution_copy() {
        use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
        let caller = TrackedAttribution::Minimal(MinimalAttribution::new(
            ClientName::new("c".repeat(64)).unwrap(),
        ));
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(50)
            .build();
        let copied = Cell::new(false);
        let error = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::caller::<wire::ProduceNativeAnalysisResponse>(
                &caller, budget,
            )?;
            copied.set(true);
            Ok(())
        })
        .unwrap_err();
        assert!(!copied.get());
        assert_eq!(error.code, ErrorCode::ResourceExhausted);
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(1024)
            .build();
        let projected = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            NativeProjectionAdmission::caller::<wire::ProduceNativeAnalysisResponse>(
                &caller, budget,
            )?;
            Ok(
                crate::mapping::tracked_attribution_mapping::TrackedAttributionMapping::attribution(
                    &caller,
                ),
            )
        })
        .unwrap();
        let Some(
            precision_contract::precision::annotation::v1::tracked_attribution::Level::Minimal(
                record,
            ),
        ) = projected.level
        else {
            panic!("minimal caller identity must be retained")
        };
        assert_eq!(record.client, caller.client().as_str());
    }
}
