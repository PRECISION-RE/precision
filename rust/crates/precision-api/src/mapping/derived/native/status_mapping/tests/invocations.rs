use super::NativeAnalysisMapping;
use precision_binary_model::InputIdentity;
use precision_fixtures::survives;
use precision_journal::{AnalysisRevision, PublicationOutcome, Sequence};
use precision_operations::{InvocationState, NativeProducerError, OperationError};
use protovalidate_buffa::Validate;
use serde_json::json;
use std::{io, path::PathBuf, sync::Arc};

#[test]
fn in_flight_invocations_keep_their_explicit_distinct_states() {
    for (original, expected) in [
        (
            InvocationState::Reconstructing,
            json!({"reconstructing":true}),
        ),
        (InvocationState::Invoking, json!({"invoking":true})),
    ] {
        let projected = NativeAnalysisMapping::invocation(&original);
        projected.validate().unwrap();
        survives(&projected);
        assert_eq!(serde_json::to_value(projected).unwrap(), expected);
    }
}

#[test]
fn completed_invocations_keep_each_exact_publication_and_original_revision() {
    for (canonical, derived) in [(0, u64::MAX), (u64::MAX, 0)] {
        let revision = AnalysisRevision::builder()
            .canonical(Sequence::new(canonical))
            .incarnation(InputIdentity::of_content(b"completed-original-store"))
            .derived(Sequence::new(derived))
            .view(InputIdentity::of_content(b"completed-original-view"))
            .build();
        let mut expected_revision = json!({"incarnation":revision.incarnation.to_string(),"view":revision.view.to_string()});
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
            let projected =
                NativeAnalysisMapping::invocation(&InvocationState::Completed { outcome });
            projected.validate().unwrap();
            survives(&projected);
            assert_eq!(
                serde_json::to_value(projected).unwrap(),
                json!({"completed":{field:expected_revision}})
            );
        }
    }
}

#[test]
fn refused_invocations_keep_public_cause_chains_and_mask_private_state_failures() {
    for (cause, expected) in [
        (
            OperationError::NativeProducer(NativeProducerError::HumanSelectionRequired),
            json!({"refused":{"code":"permission_denied","message":"native producer operation failed: native analysis selection requires a human decision"}}),
        ),
        (
            OperationError::State {
                path: PathBuf::from("private-invocation-state"),
                source: io::Error::new(io::ErrorKind::PermissionDenied, "private invocation cause"),
            },
            json!({"refused":{"code":"internal","message":"internal server error"}}),
        ),
    ] {
        let projected = NativeAnalysisMapping::invocation(&InvocationState::Refused {
            cause: Arc::new(cause),
        });
        projected.validate().unwrap();
        survives(&projected);
        assert_eq!(serde_json::to_value(projected).unwrap(), expected);
    }
}
