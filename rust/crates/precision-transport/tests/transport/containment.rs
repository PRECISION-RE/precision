//! A handler that panics fails its own call with a typed error and leaves the connection and the daemon serving.

use connectrpc::ErrorCode;
use precision_contract::precision::project::v1::{
    CheckpointRequest, GetStatusRequest, ProjectServiceClient,
};

use crate::support::{
    JOURNAL_SEQUENCE, RunningDaemon, config, endpoint_transport, in_process_transport,
};

#[tokio::test]
async fn a_panic_over_the_endpoint_is_a_typed_internal_error_and_the_next_call_works() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    let client = ProjectServiceClient::new(endpoint_transport(directory.path()).await, config());

    let failed = client.checkpoint(CheckpointRequest::default()).await;
    let next = client.get_status(GetStatusRequest::default()).await;

    assert_eq!(
        failed.err().map(|error| error.code),
        Some(ErrorCode::Internal)
    );
    assert_eq!(
        next.unwrap().into_owned().journal_sequence,
        Some(JOURNAL_SEQUENCE)
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_panic_in_process_is_a_typed_internal_error_and_the_next_call_works() {
    let client = ProjectServiceClient::new(in_process_transport(), config());

    let failed = client.checkpoint(CheckpointRequest::default()).await;
    let next = client.get_status(GetStatusRequest::default()).await;

    assert_eq!(
        failed.err().map(|error| error.code),
        Some(ErrorCode::Internal)
    );
    assert_eq!(
        next.unwrap().into_owned().journal_sequence,
        Some(JOURNAL_SEQUENCE)
    );
}
