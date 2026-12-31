//! A daemon that shuts down leaves no record behind, and finishes the calls under way first.

use std::time::Duration;

use precision_transport::{EndpointClient, EndpointRecord, TransportError};

use crate::support::{
    JOURNAL_SEQUENCE, RunningDaemon, endpoint_in, endpoint_transport, journal_sequence,
};

#[tokio::test]
async fn a_daemon_that_stopped_leaves_no_record_and_no_endpoint() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    assert_eq!(
        journal_sequence(endpoint_transport(directory.path()).await).await,
        Some(JOURNAL_SEQUENCE)
    );

    daemon.stop().await;

    let of_project = endpoint_in(directory.path());
    assert!(!EndpointRecord::path_in(of_project.path()).exists());
    let error = EndpointClient::connect(&of_project).await.unwrap_err();
    assert!(
        matches!(error, TransportError::NoDaemon { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_daemon_stops_while_a_client_is_still_connected() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    let transport = endpoint_transport(directory.path()).await;
    assert_eq!(
        journal_sequence(transport.clone()).await,
        Some(JOURNAL_SEQUENCE)
    );

    let stopped = tokio::time::timeout(Duration::from_secs(20), daemon.stop()).await;

    assert!(
        stopped.is_ok(),
        "the daemon did not stop within the drain time"
    );
    drop(transport);
}
