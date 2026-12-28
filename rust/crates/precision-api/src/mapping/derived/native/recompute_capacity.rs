use super::recompute_measure::NativeRecomputeMeasure;
use crate::mapping::response::ResponseMeasure;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::ResourceBound;

/// Proven public scheduler, reader and response-callback terminal capacity.
pub(super) struct NativeRecomputeCapacity;

impl NativeRecomputeCapacity {
    /// Known request facts with checked-u64 widths for the not-yet-measured candidate.
    pub(super) fn candidate_template(
        mut known: wire::NativeResponseCapacityDetailsView<'_>,
    ) -> wire::NativeResponseCapacityDetailsView<'_> {
        known.singleton_reservation_bytes = u64::MAX;
        known.cumulative_reservation_bytes = u64::MAX;
        known.scope = wire::NativeResponseCapacityScope::Singleton.into();
        known.phase = wire::NativeResponseCapacityPhase::CandidateSuccess.into();
        known
    }

    pub(super) fn terminal_details(
        server: u64,
        client: Option<u64>,
        effective: u64,
    ) -> wire::NativeResponseCapacityDetailsView<'static> {
        const NAMESPACE: &str =
            match str::from_utf8(&[b'a'; precision_binary_model::SHA256_HEX_CHARS]) {
                Ok(text) => text,
                Err(_) => panic!("the namespace template is hexadecimal ASCII"),
            };
        wire::NativeResponseCapacityDetailsView {
            namespace_id: NAMESPACE,
            server_limit_bytes: server,
            client_limit_bytes: client,
            effective_limit_bytes: effective,
            committed_prefix_bytes: effective,
            residual_bytes: effective,
            terminal_reservation_bytes: u64::MAX,
            singleton_reservation_bytes: u64::MAX,
            cumulative_reservation_bytes: u64::MAX,
            scope: wire::NativeResponseCapacityScope::Cumulative.into(),
            phase: wire::NativeResponseCapacityPhase::GuaranteedOutcome.into(),
            ..Default::default()
        }
    }

    pub(super) const GLOBAL_MESSAGE_BYTES: usize = 346;
    pub(super) const CANDIDATE_MESSAGE_BYTES: usize = 782;
    const GLOBAL_MESSAGE: &'static str = match str::from_utf8(&[b'x'; Self::GLOBAL_MESSAGE_BYTES]) {
        Ok(message) => message,
        Err(_) => panic!("the terminal capacity template is ASCII"),
    };
    const CANDIDATE_MESSAGE: &'static str =
        match str::from_utf8(&[b'x'; Self::CANDIDATE_MESSAGE_BYTES]) {
            Ok(message) => message,
            Err(_) => panic!("the candidate capacity template is ASCII"),
        };
    const TERMINAL_FRAME_BYTES: usize = size_of::<wire::NativeOperationRefusalView<'static>>()
        + size_of::<Result<u64, OperationError>>()
        + size_of::<&str>();

    /// Complete failure item reservation for a successfully prepared native candidate.
    ///
    /// # Errors
    /// Original record, cumulative resource, codec or deadline refusal.
    pub(super) fn candidate_bytes(
        details: &wire::NativeResponseCapacityDetailsView<'_>,
        observed: precision_journal::AnalysisRevision,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        budget
            .context()
            .resources()
            .check(
                ResourceBound::ProjectRecordSize,
                Self::CANDIDATE_MESSAGE_BYTES as u64,
            )
            .map_err(PassStop::from)
            .map_err(NativeProducerError::from)?;
        let mut maximum = 0;
        for scope in [
            wire::NativeResponseCapacityScope::Singleton,
            wire::NativeResponseCapacityScope::Cumulative,
        ] {
            budget
                .charge_payload(size_of::<wire::NativeResponseCapacityDetailsView<'_>>())
                .map_err(NativeProducerError::from)?;
            budget
                .charge_storage::<wire::NativeResponseCapacityDetailsView<'_>>(0)
                .map_err(NativeProducerError::from)?;
            let mut alternative = details.clone();
            alternative.scope = scope.into();
            let bytes = NativeRecomputeMeasure::refused(
                details.namespace_id,
                observed,
                wire::NativeOperationRefusalView {
                    code: connectrpc::ErrorCode::ResourceExhausted.as_str(),
                    message: Self::CANDIDATE_MESSAGE,
                    response_capacity: alternative.into(),
                    ..Default::default()
                },
                measure,
                budget,
            )?;
            maximum = maximum.max(bytes);
        }
        Ok(maximum)
    }

    /// Complete terminal field reservation through the authoritative response codec.
    ///
    /// # Errors
    /// Original record, cumulative resource, codec or deadline refusal.
    pub(super) fn terminal_bytes(
        details: &wire::NativeResponseCapacityDetailsView<'_>,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        budget
            .context()
            .resources()
            .check(
                ResourceBound::ProjectRecordSize,
                Self::GLOBAL_MESSAGE_BYTES as u64,
            )
            .map_err(PassStop::from)
            .map_err(NativeProducerError::from)?;
        budget
            .charge_payload(Self::TERMINAL_FRAME_BYTES)
            .map_err(NativeProducerError::from)?;
        let ordinary = NativeRecomputeMeasure::terminal_view(
            &wire::NativeOperationRefusalView {
                code: connectrpc::ErrorCode::FailedPrecondition.as_str(),
                message: Self::GLOBAL_MESSAGE,
                ..Default::default()
            },
            measure,
            budget,
        )?;
        if details.effective_limit_bytes == u64::MAX {
            return Ok(ordinary);
        }
        budget
            .charge_payload(
                crate::mapping::ResponseEncoding::display_state_bytes()
                    + size_of::<OperationError>()
                    + size_of::<crate::errors::ErrorDiagnostic<'static>>()
                    + crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
                        std::io::Error,
                    >(),
            )
            .map_err(NativeProducerError::from)?;
        let bound: OperationError = precision_resource_bounds::ResourceBoundError::LimitReached {
            bound: ResourceBound::ApiResponseSize,
            limit: details.effective_limit_bytes,
            attempted: u64::MAX,
        }
        .into();
        let bytes = crate::mapping::ResponseEncoding::display_length(
            crate::ErrorCodes::public_diagnostic(&bound),
        )
        .map_err(|source| {
            NativeProducerError::from(crate::errors::NativeResponseMeasurementError::new(
                connectrpc::ErrorCode::Internal,
                "native response capacity diagnostic cannot be measured",
                source,
            ))
        })?;
        budget.checkpoint().map_err(NativeProducerError::from)?;
        let message = usize::try_from(bytes)
            .ok()
            .and_then(|bytes| Self::GLOBAL_MESSAGE.get(..bytes))
            .ok_or_else(|| {
                NativeProducerError::from(
                    super::error::NativeProjectionError::CapacityDiagnosticTemplate { bytes },
                )
            })?;
        budget
            .charge_storage::<wire::NativeResponseCapacityDetailsView<'_>>(0)
            .map_err(NativeProducerError::from)?;
        let capacity = NativeRecomputeMeasure::terminal_view(
            &wire::NativeOperationRefusalView {
                code: crate::ErrorCodes::code(&bound).as_str(),
                message,
                response_capacity: details.clone().into(),
                ..Default::default()
            },
            measure,
            budget,
        )?;
        Ok(ordinary.max(capacity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorCodes;
    use precision_binary_model::InputIdentity;
    use std::error::Error;

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step, its order being what it checks"
    )]
    fn candidate_template_matches_the_complete_refusal_and_original_record_cause() {
        use super::super::admission::NativeProjectionAdmission;
        use crate::mapping::response::ResponseEncoding;
        use precision_resource_bounds::{ResourceBoundError, ResourceBounds};
        use std::sync::Arc;
        fn known_details(namespace: &str) -> wire::NativeResponseCapacityDetailsView<'_> {
            wire::NativeResponseCapacityDetailsView {
                namespace_id: namespace,
                server_limit_bytes: 10_000,
                client_limit_bytes: None,
                effective_limit_bytes: 10_000,
                committed_prefix_bytes: 100,
                terminal_reservation_bytes: 30,
                residual_bytes: 9870,
                ..Default::default()
            }
        }
        let namespace =
            precision_claims::NamespaceId::new(InputIdentity::of_content(b"failure-capacity"));
        let observed = super::super::test_support::result_revisions().0;
        for codec in [
            connectrpc::CodecFormat::Proto,
            connectrpc::CodecFormat::Json,
        ] {
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES as u64)
                .build();
            let (_owner, context) = NativeProjectionAdmission::owned_context(
                &bounds,
                Arc::new(precision_clock::SystemClock),
            );
            let mut budget = PassBudget::new(&context);
            let empty = super::super::test_support::initiating_response();
            let measure = NativeRecomputeMeasure::empty_response(
                &empty,
                ResponseEncoding::new(codec),
                &mut budget,
            )
            .unwrap();
            let measured = namespace
                .identity()
                .with_hexadecimal_text(|text| {
                    NativeRecomputeCapacity::candidate_bytes(
                        &NativeRecomputeCapacity::candidate_template(known_details(text)),
                        observed,
                        &measure,
                        &mut budget,
                    )
                })
                .unwrap();
            let mut actual_maximum = 0;
            let capacity_cause: OperationError = super::super::error::NativeResponseCapacityError {
                namespace,
                limit: 10_000,
                server_limit: 10_000,
                client_limit: None,
                prefix_bytes: 100,
                terminal_bytes: 30,
                terminal_framed_bytes: 30,
                residual_bytes: 9870,
                singleton_bytes: u64::MAX,
                cumulative_bytes: u64::MAX,
            }
            .into();
            let capacity_code = ErrorCodes::code(&capacity_cause);
            assert_eq!(capacity_code, connectrpc::ErrorCode::ResourceExhausted);
            for scope in [
                wire::NativeResponseCapacityScope::Singleton,
                wire::NativeResponseCapacityScope::Cumulative,
            ] {
                let item = wire::NativeRecomputeResult {
                    namespace_id: namespace.identity().to_string(),
                    observed_revision: super::super::super::AnalysisRevisionMapping::revision(
                        observed,
                    )
                    .into(),
                    outcome: Some(wire::native_recompute_result::Outcome::Refused(Box::new(
                        wire::NativeOperationRefusal {
                            code: capacity_code.as_str().into(),
                            message: NativeRecomputeCapacity::CANDIDATE_MESSAGE.into(),
                            response_capacity: wire::NativeResponseCapacityDetails {
                                namespace_id: namespace.identity().to_string(),
                                server_limit_bytes: 10_000,
                                client_limit_bytes: None,
                                effective_limit_bytes: 10_000,
                                committed_prefix_bytes: 100,
                                terminal_reservation_bytes: 30,
                                residual_bytes: 9870,
                                singleton_reservation_bytes: u64::MAX,
                                cumulative_reservation_bytes: u64::MAX,
                                scope: scope.into(),
                                phase: wire::NativeResponseCapacityPhase::CandidateSuccess.into(),
                                ..Default::default()
                            }
                            .into(),
                            ..Default::default()
                        },
                    ))),
                    ..Default::default()
                };
                let actual = match codec {
                    connectrpc::CodecFormat::Proto => {
                        connectrpc::codec::encode_proto(&item).unwrap()
                    }
                    connectrpc::CodecFormat::Json => connectrpc::codec::encode_json(&item).unwrap(),
                    _ => panic!("the fixture enumerates protobuf and JSON"),
                };
                let mut ordinary = item.clone();
                let Some(wire::native_recompute_result::Outcome::Refused(ref mut refusal)) =
                    ordinary.outcome
                else {
                    panic!("the fixture contains a refused outcome");
                };
                refusal.code = connectrpc::ErrorCode::FailedPrecondition.as_str().into();
                refusal.response_capacity = buffa::MessageField::default();
                let ordinary = match codec {
                    connectrpc::CodecFormat::Proto => {
                        connectrpc::codec::encode_proto(&ordinary).unwrap()
                    }
                    connectrpc::CodecFormat::Json => {
                        connectrpc::codec::encode_json(&ordinary).unwrap()
                    }
                    _ => panic!("the fixture enumerates protobuf and JSON"),
                };
                assert!(actual.len() >= ordinary.len());
                assert!(measured >= actual.len() as u64);
                actual_maximum = actual_maximum.max(actual.len() as u64);
            }
            assert_eq!(measured, actual_maximum);
            let refused_bounds = ResourceBounds::builder()
                .project_record_size_bytes(
                    NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES as u64 - 1,
                )
                .build();
            let (_owner, context) = NativeProjectionAdmission::owned_context(
                &refused_bounds,
                Arc::new(precision_clock::SystemClock),
            );
            let mut budget = PassBudget::new(&context);
            let error = namespace
                .identity()
                .with_hexadecimal_text(|text| {
                    NativeRecomputeCapacity::candidate_bytes(
                        &NativeRecomputeCapacity::candidate_template(known_details(text)),
                        observed,
                        &measure,
                        &mut budget,
                    )
                })
                .unwrap_err();
            let error = ErrorCodes::of(error);
            assert!(
                matches!(super::super::test_support::bound(&error), ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordSize, limit, attempted } if *limit == NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES as u64 - 1 && *attempted == NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES as u64)
            );
        }
    }

    #[test]
    fn terminal_template_matches_complete_attributed_encoding_in_both_codecs() {
        use super::super::admission::NativeProjectionAdmission;
        use crate::mapping::response::ResponseEncoding;
        use precision_resource_bounds::ResourceBounds;
        use std::sync::Arc;
        for codec in [
            connectrpc::CodecFormat::Proto,
            connectrpc::CodecFormat::Json,
        ] {
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(NativeRecomputeCapacity::GLOBAL_MESSAGE_BYTES as u64)
                .build();
            let (_owner, context) = NativeProjectionAdmission::owned_context(
                &bounds,
                Arc::new(precision_clock::SystemClock),
            );
            let mut budget = PassBudget::new(&context);
            let empty = super::super::test_support::initiating_response();
            let measure = NativeRecomputeMeasure::empty_response(
                &empty,
                ResponseEncoding::new(codec),
                &mut budget,
            )
            .unwrap();
            let terminal = NativeRecomputeCapacity::terminal_bytes(
                &NativeRecomputeCapacity::terminal_details(10_000, Some(9000), 9000),
                &measure,
                &mut budget,
            )
            .unwrap();
            let reservation = NativeRecomputeMeasure::with_stop(
                measure.empty_length(),
                terminal,
                &measure,
                &mut budget,
            )
            .unwrap();
            let expected = super::super::test_support::encoded_terminal_maximum(
                empty,
                10_000,
                Some(9000),
                codec,
            );
            assert_eq!(expected, reservation);
            assert_eq!(
                connectrpc::ErrorCode::FailedPrecondition.as_str().len() as u64,
                ErrorCodes::maximum_code_bytes()
            );
            println!("complete terminal capacity codec={codec:?} bytes={reservation}");
        }
    }

    #[test]
    fn global_namespace_refusals_have_complete_finite_public_widths() {
        use precision_claims::NamespaceId;
        use precision_journal::{
            DerivedError, JournalError, NamespaceUnverified, UnverifiedFigure, UnverifiedOperation,
        };
        let namespace = NamespaceId::new(InputIdentity::of_content(b"global-diagnostic-width"));
        let identity = namespace.identity().to_string();
        let mut maximum = 0;
        for operation in [
            UnverifiedOperation::HeaderValidation,
            UnverifiedOperation::AttestationRow,
            UnverifiedOperation::RowValidation,
        ] {
            let operation_name = match operation {
                UnverifiedOperation::HeaderValidation => "HeaderValidation",
                UnverifiedOperation::AttestationRow => "AttestationRow",
                UnverifiedOperation::RowValidation => "RowValidation",
            };
            for figure in [
                UnverifiedFigure::Exact(u64::MAX),
                UnverifiedFigure::LowerBound(u64::MAX),
            ] {
                let figure_name = match figure {
                    UnverifiedFigure::Exact(_) => "Exact",
                    UnverifiedFigure::LowerBound(_) => "LowerBound",
                };
                let outcome = NamespaceUnverified {
                    namespace,
                    operation,
                    limit: u64::MAX - 1,
                    figure,
                };
                let operation = OperationError::from(JournalError::Derived(
                    DerivedError::NamespaceUnverified { outcome },
                ));
                assert_eq!(
                    ErrorCodes::code(&operation),
                    connectrpc::ErrorCode::ResourceExhausted
                );
                let message = ErrorCodes::diagnostic(&operation).to_string();
                let expected = format!(
                    "the journal failed: derived catalog operation refused: namespace metadata is unverified under the current pass memory: NamespaceUnverified {{ namespace: NamespaceId(InputIdentity({identity})), operation: {operation_name}, limit: 18446744073709551614, figure: {figure_name}(18446744073709551615) }}"
                );
                assert_eq!(message, expected);
                assert!(message.is_ascii());
                assert!(
                    !message
                        .bytes()
                        .any(|byte| matches!(byte, b'"' | b'\\' | 0..=31))
                );
                maximum = maximum.max(message.len());
                let journal = operation
                    .source()
                    .unwrap()
                    .downcast_ref::<JournalError>()
                    .unwrap();
                let derived = journal
                    .source()
                    .unwrap()
                    .downcast_ref::<DerivedError>()
                    .unwrap();
                assert!(
                    matches!(derived, DerivedError::NamespaceUnverified { outcome: retained } if *retained == outcome)
                );
                assert!(derived.source().is_none());
                println!(
                    "global namespace diagnostic {operation_name}/{figure_name}: bytes={}",
                    message.len()
                );
            }
        }
        assert_eq!(maximum, 346);
        assert_eq!(maximum, NativeRecomputeCapacity::GLOBAL_MESSAGE_BYTES);
    }
}
