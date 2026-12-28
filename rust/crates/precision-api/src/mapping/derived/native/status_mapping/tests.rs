use super::NativeAnalysisMapping;
use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceId, Producer, ProducerName, ProducerVersion};
use precision_fixtures::survives;
use precision_journal::{NamespaceState, PendingCause, RetentionHold};
use protovalidate_buffa::Validate;
use serde_json::{Value, json};

mod invocations;

fn check(original: &PendingCause, expected: &Value) {
    check_retained(original, None, expected);
}

fn check_retained(original: &PendingCause, retention: Option<&RetentionHold>, expected: &Value) {
    let projected = NativeAnalysisMapping::pending(original, retention);
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(&serde_json::to_value(projected).unwrap(), expected);
}

#[test]
fn each_scalar_pending_cause_remains_distinct_and_current_is_explicit() {
    for (original, expected) in [
        (PendingCause::ChangedReads, json!({"changedReads":true})),
        (PendingCause::MissingOutput, json!({"missingOutput":true})),
        (
            PendingCause::ReconstructionRequired,
            json!({"reconstructionRequired":true}),
        ),
        (PendingCause::Invoking, json!({"invoking":true})),
        (PendingCause::RecipeChanged, json!({"recipeChanged":true})),
    ] {
        check(&original, &expected);
    }
    let current = NativeAnalysisMapping::namespace_state(&NamespaceState::Current, None);
    current.validate().unwrap();
    survives(&current);
    assert_eq!(
        serde_json::to_value(current).unwrap(),
        json!({"current":true})
    );
}

#[test]
fn unavailable_producer_and_complete_dependency_component_keep_original_identity() {
    let producer = Producer::builder()
        .name(ProducerName::new("native-λ-provider").unwrap())
        .version(ProducerVersion::new("compiler-variant+custom").unwrap())
        .build();
    check(
        &PendingCause::UnavailableProducer { producer },
        &json!({"unavailableProducer":{"name":"native-λ-provider","version":"compiler-variant+custom"}}),
    );
    let namespaces = [
        NamespaceId::new(InputIdentity::of_content(b"first")),
        NamespaceId::new(InputIdentity::of_content(b"second")),
    ];
    let expected = namespaces
        .iter()
        .map(|namespace| namespace.identity().to_string())
        .collect::<Vec<_>>();
    check(
        &PendingCause::Cycle {
            namespaces: namespaces.to_vec(),
        },
        &json!({"cycle":{"namespaces":expected}}),
    );
    let confirmed = InputIdentity::of_content(b"confirmed");
    let observed = InputIdentity::of_content(b"observed");
    check(
        &PendingCause::Drift {
            confirmed,
            observed,
        },
        &json!({"drift":{
            "confirmedContentDigest": confirmed.to_string(),
            "observedContentDigest": observed.to_string(),
            "confirmingOperation": "ConfirmDriftedNativeAnalysis",
        }}),
    );
    let candidate = InputIdentity::of_content(b"candidate");
    let evidence = EvidenceAddress::new(InputIdentity::of_content(b"evidence"));
    check(
        &PendingCause::BaselineUnavailable {
            candidate,
            evidence,
        },
        &json!({"baselineUnavailable":{
            "candidateContentDigest": candidate.to_string(),
            "evidenceAddress": evidence.identity().to_string(),
            "confirmingOperation": "ConfirmRecoveredNativeAnalysis",
        }}),
    );
    for (limit, name, remedy) in [
        (
            precision_journal::RetentionLimit::EntryCount,
            "entry_count",
            "raise the bound, or recompute the namespace with ProduceNativeAnalysis for its selected request",
        ),
        (
            precision_journal::RetentionLimit::PassMemory,
            "pass_memory",
            "raise the pass memory to at least the figure the namespace retains",
        ),
    ] {
        check_retained(
            &PendingCause::RetentionBound { limit },
            Some(&RetentionHold {
                limit,
                limit_value: 4_317,
                measure: 4_318,
            }),
            &json!({"retentionBound":{
                "bound": name,
                "remedy": remedy,
                "limit": "4317",
                "measure": "4318",
            }}),
        );
    }
    let pending = NativeAnalysisMapping::namespace_state(
        &NamespaceState::Pending {
            cause: PendingCause::MissingOutput,
        },
        None,
    );
    pending.validate().unwrap();
    survives(&pending);
    assert_eq!(
        serde_json::to_value(pending).unwrap(),
        json!({"pending":{"missingOutput":true}})
    );
}

#[test]
fn the_catalogue_usage_projects_every_unit_with_the_limits_and_whether_they_are_exceeded() {
    use precision_journal::CatalogUsage;
    use precision_resource_bounds::ResourceBounds;
    let usage = CatalogUsage {
        namespaces: 2,
        physical_headers: 3,
        historical_headers: 0,
        invalid_headers: 0,
        namespace_bytes: 5_000,
        attestation_bytes: 300,
        control_bytes: 200,
        lifecycle_bytes: 40,
        reserved_lifecycle_bytes: 500,
        out_of_envelope_bytes: 0,
    };
    let within = NativeAnalysisMapping::usage(&usage, &ResourceBounds::default());
    within.validate().unwrap();
    survives(&within);
    assert_eq!(
        serde_json::to_value(&within).unwrap(),
        json!({
            "namespaces": "2",
            "physicalHeaders": "3",
            "namespaceBytes": "5000",
            "attestationBytes": "300",
            "controlBytes": "200",
            "lifecycleBytes": "40",
            "reservedLifecycleBytes": "500",
            "actualBytes": "5500",
            "outputBytes": "5460",
            "reservedBytes": "5960",
            "byteLimit": "268435456",
            "namespaceLimit": "65536",
        })
    );
    let over = NativeAnalysisMapping::usage(
        &usage,
        &ResourceBounds::builder()
            .derived_cache_size_bytes(5_959)
            .build(),
    );
    assert!(over.over_limit, "W is one byte over the byte limit");
    assert_eq!(over.byte_limit, 5_959);
    let count = NativeAnalysisMapping::usage(
        &usage,
        &ResourceBounds::builder().derived_cache_count(2).build(),
    );
    assert!(
        count.over_limit,
        "the physical count exceeds the limit while the logical count fits"
    );
    assert_eq!(count.namespaces, 2);
    assert_eq!(count.physical_headers, 3);
}

#[test]
fn an_unverified_namespace_names_its_operation_limit_and_figure_with_its_label() {
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_journal::{NamespaceUnverified, UnverifiedFigure, UnverifiedOperation};
    let namespace = NamespaceId::new(InputIdentity::of_content(b"unverified"));
    let outcome = |operation, figure| NamespaceUnverified {
        namespace,
        operation,
        limit: 100,
        figure,
    };

    let header = NativeAnalysisMapping::unverified(&outcome(
        UnverifiedOperation::HeaderValidation,
        UnverifiedFigure::LowerBound(104),
    ));
    let row = NativeAnalysisMapping::unverified(&outcome(
        UnverifiedOperation::AttestationRow,
        UnverifiedFigure::Exact(136),
    ));

    assert_eq!(
        serde_json::to_value(&header).unwrap(),
        json!({
            "namespaceId": namespace.identity().to_string(),
            "operation": "header_validation",
            "bound": "pass_memory",
            "limit": "100",
            "figure": "104",
            "figureKind": "lower_bound",
            "remedy": "raise the pass memory above 100: the operation needs at least 104",
        })
    );
    assert_eq!(row.figure_kind, "exact");
    assert_eq!(row.operation, "attestation_row");
    assert_eq!(row.remedy, "raise the pass memory to at least 136");
}
