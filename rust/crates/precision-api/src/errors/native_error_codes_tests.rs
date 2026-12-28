use super::error_codes::ErrorCodes;
use connectrpc::ErrorCode;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassStop;
use precision_resource_bounds::{ResourceBound, ResourceBoundError};
use std::error::Error;

#[test]
fn listing_identity_refusal_keeps_its_numeric_source_and_internal_masking() {
    let response = ErrorCodes::of(OperationError::NativeProducer(
        NativeProducerError::ListingEmission(
            precision_project_format::EmissionError::UnsafeInteger {
                negative: false,
                magnitude: 9_007_199_254_740_992,
            },
        ),
    ));
    assert_eq!(response.code, ErrorCode::Internal);
    assert_eq!(
        response.message.as_deref(),
        Some(super::constants::INTERNAL_ERROR_MESSAGE)
    );
    let mut source = response.source();
    let mut retained = false;
    while let Some(cause) = source {
        retained |= matches!(
            cause.downcast_ref::<precision_project_format::EmissionError>(),
            Some(precision_project_format::EmissionError::UnsafeInteger {
                negative: false,
                magnitude: 9_007_199_254_740_992,
            })
        );
        source = cause.source();
    }
    assert!(retained);
}

#[test]
fn unverified_namespace_operations_are_resource_exhausted_with_the_full_cause() {
    let outcome = precision_journal::NamespaceUnverified {
        namespace: precision_claims::NamespaceId::new(
            precision_binary_model::InputIdentity::of_content(b"held"),
        ),
        operation: precision_journal::UnverifiedOperation::HeaderValidation,
        limit: 100,
        figure: precision_journal::UnverifiedFigure::LowerBound(200),
    };
    let response = ErrorCodes::of(OperationError::from(
        precision_journal::JournalError::Derived(
            precision_journal::DerivedError::NamespaceUnverified { outcome },
        ),
    ));
    assert_eq!(response.code, ErrorCode::ResourceExhausted);
    let mut source = response.source();
    let mut retained = false;
    while let Some(current) = source {
        retained |= matches!(current.downcast_ref::<precision_journal::DerivedError>(),
            Some(precision_journal::DerivedError::NamespaceUnverified { outcome: held }) if *held == outcome);
        source = current.source();
    }
    assert!(retained);
}

#[test]
fn checked_resource_declaration_failures_remain_internal_with_their_typed_cause() {
    for cause in [
        precision_resource_bounds::ResourceRunError::Undeclared {
            bound: ResourceBound::InputSize,
        },
        precision_resource_bounds::ResourceRunError::IdentityRequired {
            bound: ResourceBound::PassMemory,
        },
        precision_resource_bounds::ResourceRunError::MemoryAccountMismatch,
    ] {
        let response = ErrorCodes::of(OperationError::NativeProducer(
            NativeProducerError::Coordination(PassStop::from(cause)),
        ));
        assert_eq!(response.code, ErrorCode::Internal);
        assert_eq!(
            response.message.as_deref(),
            Some(super::constants::INTERNAL_ERROR_MESSAGE)
        );
        let mut source = response.source();
        let mut retained = false;
        while let Some(current) = source {
            retained |= current.downcast_ref::<precision_resource_bounds::ResourceRunError>()
                == Some(&cause);
            source = current.source();
        }
        assert!(retained);
    }
}

#[test]
fn hosted_projection_operations_keep_typed_codes_and_private_masking() {
    let pass = HostedNativeRefusal(
        precision_pass_host::PassIdentity::built_in("native-projection-code-test").unwrap(),
    );
    let host = precision_pass_host::PassHost::builder()
        .bounds(precision_resource_bounds::ResourceBounds::default())
        .selection(precision_pass_host::PassSelection::normal())
        .record(std::sync::Arc::new(
            precision_pass_host::MemoryInFlightRecord::new(),
        ))
        .build();
    for (source, expected) in [
        (
            OperationError::NativeProducer(NativeProducerError::Coordination(PassStop::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 1,
                    attempted: 2,
                },
            ))),
            ErrorCode::ResourceExhausted,
        ),
        (
            OperationError::NativeProducer(NativeProducerError::Coordination(
                PassStop::DeadlineReached,
            )),
            ErrorCode::DeadlineExceeded,
        ),
        (
            OperationError::State {
                path: std::path::PathBuf::from("private-projection-state"),
                source: std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "private projection cause",
                ),
            },
            ErrorCode::Internal,
        ),
    ] {
        let failure = host
            .run_with(&pass, precision_pass_host::PassTrigger::Requested, |_| {
                Err::<std::ops::ControlFlow<()>, _>(PassStop::failed(source))
            })
            .unwrap_err();
        let response = ErrorCodes::of(OperationError::from(failure));
        assert_eq!(response.code, expected);
        if expected == ErrorCode::Internal {
            assert_eq!(
                response.message.as_deref(),
                Some(super::constants::INTERNAL_ERROR_MESSAGE)
            );
        }
        let mut nested = response.source().unwrap().source();
        let mut retained = false;
        while let Some(cause) = nested {
            retained |= cause.downcast_ref::<OperationError>().is_some();
            nested = cause.source();
        }
        assert!(retained);
    }
}

#[test]
fn actual_native_permission_state_deadline_and_budget_have_distinct_codes() {
    let allocation = Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err();
    for (source, expected) in [
        (
            NativeProducerError::RecipeAllocation(allocation),
            ErrorCode::ResourceExhausted,
        ),
        (
            NativeProducerError::HumanSelectionRequired,
            ErrorCode::PermissionDenied,
        ),
        (
            NativeProducerError::Coordination(PassStop::DeadlineReached),
            ErrorCode::DeadlineExceeded,
        ),
        (
            NativeProducerError::Coordination(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit: 1,
                attempted: 2,
            })),
            ErrorCode::ResourceExhausted,
        ),
        (NativeProducerError::UnacceptedInput, ErrorCode::Internal),
        (NativeProducerError::MissingPreparation, ErrorCode::Internal),
    ] {
        let response = ErrorCodes::of(OperationError::NativeProducer(source));
        assert_eq!(response.code, expected);
        let operation = response
            .source()
            .unwrap()
            .downcast_ref::<OperationError>()
            .unwrap();
        assert!(
            operation
                .source()
                .unwrap()
                .downcast_ref::<NativeProducerError>()
                .is_some()
        );
    }
}

#[test]
fn wrapped_native_qualification_and_catalog_budget_sources_remain_walkable() {
    let bound = ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 1,
        attempted: 2,
    };
    for source in [
        NativeProducerError::Qualification(
            precision_static_analysis::NativeQualificationError::Pass(PassStop::Bound(bound)),
        ),
        NativeProducerError::Certificate(precision_journal::DerivedError::Bound(bound)),
    ] {
        let response = ErrorCodes::of(OperationError::NativeProducer(source));
        assert_eq!(response.code, ErrorCode::ResourceExhausted);
        let mut cause = response.source();
        let mut retained = false;
        while let Some(source) = cause {
            if let Some(actual) = source.downcast_ref::<ResourceBoundError>() {
                assert_eq!(actual, &bound);
                retained = true;
            }
            cause = source.source();
        }
        assert!(retained);
    }
}

#[test]
fn hosted_native_selection_refusal_uses_the_same_owner_as_direct_invocation() {
    let pass = HostedNativeRefusal(
        precision_pass_host::PassIdentity::built_in("native-error-code-fixture").unwrap(),
    );
    let host = precision_pass_host::PassHost::builder()
        .bounds(precision_resource_bounds::ResourceBounds::default())
        .selection(precision_pass_host::PassSelection::normal())
        .record(std::sync::Arc::new(
            precision_pass_host::MemoryInFlightRecord::new(),
        ))
        .build();
    let failure = host
        .run(&pass, precision_pass_host::PassTrigger::Requested)
        .unwrap_err();
    let response = ErrorCodes::of(OperationError::from(failure));
    assert_eq!(response.code, ErrorCode::PermissionDenied);
    let mut cause = response.source();
    let mut retained = false;
    while let Some(source) = cause {
        retained |= matches!(
            source.downcast_ref::<NativeProducerError>(),
            Some(NativeProducerError::HumanSelectionRequired)
        );
        cause = source.source();
    }
    assert!(retained);
}

#[derive(Debug)]
struct HostedNativeRefusal(precision_pass_host::PassIdentity);

impl precision_pass_host::Pass for HostedNativeRefusal {
    type Output = ();
    fn identity(&self) -> &precision_pass_host::PassIdentity {
        &self.0
    }
    fn run(
        &self,
        _: &precision_pass_host::PassContext,
    ) -> Result<std::ops::ControlFlow<()>, PassStop> {
        Err(PassStop::failed(
            NativeProducerError::HumanSelectionRequired,
        ))
    }
}

fn fixture_analysis_revision() -> precision_journal::AnalysisRevision {
    precision_journal::AnalysisRevision::builder()
        .canonical(precision_journal::Sequence::NONE)
        .incarnation(precision_binary_model::InputIdentity::of_content(
            b"api-view-fixture",
        ))
        .derived(precision_journal::Sequence::NONE)
        .view(precision_binary_model::InputIdentity::of_content(
            b"selected-view",
        ))
        .build()
}

#[test]
fn complete_view_conflicts_are_aborted_and_keep_both_original_stamps() {
    let expected = fixture_analysis_revision();
    let actual = precision_journal::AnalysisRevision {
        derived: precision_journal::Sequence::new(1),
        ..expected
    };
    let conflict = precision_journal::AnalysisRevisionConflict::builder()
        .expected(expected)
        .actual(actual)
        .build();
    let response = ErrorCodes::of(OperationError::from(precision_journal::JournalError::from(
        conflict,
    )));
    assert_eq!(response.code, ErrorCode::Aborted);
    let mut source = response.source();
    let mut retained = false;
    while let Some(cause) = source {
        if let Some(conflict) = cause.downcast_ref::<precision_journal::AnalysisRevisionConflict>()
        {
            assert_eq!(conflict.expected, expected);
            assert_eq!(conflict.actual, actual);
            retained = true;
        }
        source = cause.source();
    }
    assert!(retained);
}

#[test]
fn changed_examined_provenance_is_aborted_and_preserves_the_complete_original_payload() {
    use precision_claims::{
        ExaminedAnalysis, ExaminedNamespace, ExaminedNamespaceEntry, NamespaceId, ReadCertificate,
    };
    let revision = fixture_analysis_revision();
    let analysis = ExaminedAnalysis::builder()
        .revision(revision)
        .namespaces(vec![ExaminedNamespaceEntry::Inline(
            ExaminedNamespace::builder()
                .namespace(NamespaceId::new(
                    precision_binary_model::InputIdentity::of_content(b"api-examined-recipe"),
                ))
                .read_revision(revision)
                .reads(ReadCertificate::new(Vec::new()))
                .references(Vec::new())
                .build(),
        )])
        .build();
    let conflict = "11".repeat(32).parse().unwrap();
    let response = ErrorCodes::of(OperationError::from(
        precision_journal::JournalError::ConflictReviewAnalysisChanged {
            conflict,
            expected: None,
            actual: Some(Box::new(analysis.clone())),
        },
    ));
    assert_eq!(response.code, ErrorCode::Aborted);
    let operation = response
        .source()
        .unwrap()
        .downcast_ref::<OperationError>()
        .unwrap();
    let journal = operation
        .source()
        .unwrap()
        .downcast_ref::<precision_journal::JournalError>()
        .unwrap();
    assert!(
        matches!(journal, precision_journal::JournalError::ConflictReviewAnalysisChanged {
        conflict: actual_conflict, expected: None, actual: Some(actual)
    } if *actual_conflict == conflict && actual.as_ref() == &analysis)
    );
}

#[test]
fn a_pre_image_refusal_is_aborted_and_names_its_file() {
    let response = ErrorCodes::of(OperationError::from(
        precision_journal::JournalError::PreImageDiverged(Box::new(
            precision_journal::PreImageDivergence {
                sequence: precision_journal::Sequence::new(2),
                file: precision_project_format::ProjectFile::Manifest,
                expected: precision_journal::ContentDigest::of(b"pre-image"),
                found: precision_journal::ContentDigest::of(b"outside"),
            },
        )),
    ));
    assert_eq!(response.code, ErrorCode::Aborted);
}

#[test]
fn a_baseline_confirmation_that_cannot_apply_is_a_failed_precondition_naming_its_state() {
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_journal::{DerivedError, JournalError};
    let namespace = NamespaceId::new(InputIdentity::of_content(b"api-confirmation"));
    let digest = InputIdentity::of_content(b"api-candidate");
    for refusal in [
        DerivedError::NotPendingDrift {
            namespace,
            state: "absent".to_owned(),
        },
        DerivedError::NotPendingRecovery {
            namespace,
            state: "absent".to_owned(),
        },
        DerivedError::RecoveryCandidateChanged {
            namespace,
            requested: digest,
            held: Box::new(InputIdentity::of_content(b"api-held-candidate")),
        },
        DerivedError::RecoveryEvidenceChanged { namespace },
    ] {
        let response = ErrorCodes::of(OperationError::from(JournalError::from(refusal)));
        assert_eq!(response.code, ErrorCode::FailedPrecondition);
    }
}

#[test]
fn a_namespace_held_above_a_retention_bound_is_resource_exhausted_and_names_its_remedies() {
    let response = ErrorCodes::of(OperationError::NativeProducer(
        NativeProducerError::HeldAboveRetentionBound {
            namespace: precision_claims::NamespaceId::new(
                precision_binary_model::InputIdentity::of_content(b"held"),
            ),
            bound: precision_journal::RetentionLimit::EntryCount,
            limit: 6,
            measure: 7,
        },
    ));

    assert_eq!(response.code, ErrorCode::ResourceExhausted);
    let message = response.message.as_deref().unwrap_or_default();
    assert!(
        message.contains("entry_count")
            && message.contains("7 against 6")
            && message.contains("raise the bound")
            && message.contains("ProduceNativeAnalysis"),
        "{message}"
    );
}

#[test]
fn a_family_generation_advance_at_another_view_is_aborted() {
    use precision_binary_model::InputIdentity;
    use precision_journal::{AnalysisRevision, AnalysisRevisionConflict, JournalError, Sequence};
    let revision = |canonical| {
        AnalysisRevision::builder()
            .canonical(Sequence::new(canonical))
            .incarnation(InputIdentity::of_content(b"api-incarnation"))
            .derived(Sequence::new(1))
            .view(InputIdentity::of_content(b"api-view"))
            .build()
    };
    let conflict = AnalysisRevisionConflict::builder()
        .expected(revision(1))
        .actual(revision(2))
        .build();

    let response = ErrorCodes::of(OperationError::from(
        JournalError::FamilyGenerationViewChanged(Box::new(conflict).into()),
    ));

    assert_eq!(response.code, ErrorCode::Aborted);
}
