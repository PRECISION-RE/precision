use super::admit_observations;
use crate::{InvocationObservation, InvocationState, NativeProducerError, OperationError};
use precision_binary_model::InputIdentity;
use precision_journal::{ArbitrationSnapshot, DerivedCatalog, Sequence};
use precision_pass_host::{PassContext, PassStop};
use precision_project_format::ProjectManifest;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use std::collections::BTreeMap;
use std::sync::Arc;

mod listing_identity;

fn snapshot() -> ArbitrationSnapshot {
    ArbitrationSnapshot::builder()
        .manifest(ProjectManifest::builder().build())
        .entities(Vec::new())
        .clock(std::sync::Arc::new(precision_clock::SystemClock))
        .sequence(Sequence::NONE)
        .catalog(
            DerivedCatalog::builder()
                .incarnation(InputIdentity::of_content(b"status-admission-unit-fixture"))
                .revision(Sequence::NONE)
                .namespaces(BTreeMap::new())
                .build(),
        )
        .build()
        .unwrap()
}

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, crate::native::retention_declarations())
}

#[test]
fn original_diagnostic_payloads_cannot_hide_behind_a_small_arc_pointer() {
    let snapshot = snapshot();
    let namespace = precision_claims::NamespaceId::new(InputIdentity::of_content(
        b"diagnostic-retention-fixture",
    ));
    let context = context(ResourceBounds::builder().pass_memory_bytes(1024).build());
    let invoking = InvocationObservation::builder()
        .namespace(namespace)
        .revision(snapshot.revision())
        .state(InvocationState::Invoking)
        .build();
    admit_observations(&BTreeMap::new(), &invoking, &context).unwrap();
    let cause = Arc::new(OperationError::InputUnreadable {
        path: std::path::PathBuf::from("a".repeat(4096)),
        source: std::io::Error::from(std::io::ErrorKind::NotFound),
    });
    let refused = InvocationObservation::builder()
        .namespace(namespace)
        .revision(snapshot.revision())
        .state(InvocationState::Refused {
            cause: Arc::clone(&cause),
        })
        .build();
    let failure = admit_observations(&BTreeMap::new(), &refused, &context).unwrap_err();
    assert!(matches!(
        failure,
        NativeProducerError::Coordination(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 1024,
            ..
        }))
    ));
    assert!(
        matches!(&refused.state, InvocationState::Refused { cause: retained } if Arc::ptr_eq(retained, &cause))
    );
}
