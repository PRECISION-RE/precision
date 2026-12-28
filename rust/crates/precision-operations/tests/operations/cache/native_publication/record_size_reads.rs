//! Derived reads above the project record size: the certificate and its scheduling still work.

use super::super::support::{counting_parts, open};
use super::support::{selected_native, selected_native_with_bounds};
use crate::support::Workspace;
use precision_clock::SystemClock;
use precision_fixtures::largest_identity_encoding;
use precision_journal::NamespaceState;
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

/// Project record size below the encoded size of one read observation of the selected namespace.
const RECORD_SIZE_BELOW_ONE_READ: u64 = 200;

#[test]
fn a_selected_namespace_recomputes_under_a_record_size_below_one_read() {
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(RECORD_SIZE_BELOW_ONE_READ)
        .build();
    let (operations, _input, namespace) =
        selected_native_with_bounds(&workspace, bounds, Arc::new(SystemClock));
    operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recompute completed");
    let status = crate::support::complete_status(&operations).unwrap();
    assert_eq!(
        status.catalog.namespaces[&namespace].state().clone(),
        NamespaceState::Current
    );
}

#[test]
fn attestation_rows_above_a_lowered_record_size_still_read_back() {
    let workspace = Workspace::new();
    let (operations, _input, _namespace) = selected_native(&workspace);
    let status = crate::support::complete_status(&operations).unwrap();
    let attestation_unit = largest_identity_encoding(&status.attestations);
    operations.end_session().unwrap();
    drop(operations);
    let lowered = ResourceBounds::builder()
        .project_record_size_bytes(u64::try_from(attestation_unit - 1).unwrap())
        .build();
    let reopened = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        lowered,
    );
    let read_back = crate::support::complete_status(&reopened).unwrap();
    assert_eq!(read_back.attestations.len(), status.attestations.len());
    assert_eq!(
        read_back.catalog.namespaces.len(),
        status.catalog.namespaces.len()
    );
}
