//! A client trusts an endpoint only when it proves it knows the nonce of the record, and the name of an endpoint is
//! drawn anew for each run.

use precision_transport::{
    DaemonEndpoint, EndpointClient, EndpointDirectory, EndpointRecord, TransportError,
};

use crate::constants::NO_PEER;
use crate::support::{
    RunningDaemon, endpoint_in, endpoint_transport, in_process_transport, peer_seen,
};

#[tokio::test]
async fn a_handler_sees_the_process_that_calls_it_over_the_endpoint() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());

    let seen = peer_seen(endpoint_transport(directory.path()).await).await;

    daemon.stop().await;
    assert_eq!(seen, Some(std::process::id().to_string()));
}

#[tokio::test]
async fn a_handler_called_in_process_sees_no_peer() {
    let seen = peer_seen(in_process_transport()).await;

    assert_eq!(seen.as_deref(), Some(NO_PEER));
}

#[tokio::test]
async fn an_endpoint_that_does_not_know_the_nonce_of_the_record_is_not_trusted() {
    let directory = crate::support::private_directory();
    let forged_directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    let published = EndpointRecord::read(endpoint_in(directory.path()).path()).unwrap();
    // The other chosen folder is read for the same project, so its record is one of that project.
    let discovery = EndpointDirectory::chosen(forged_directory.path(), directory.path()).unwrap();
    discovery.prepare().unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;

        // Both discovery directories reach the genuine bound filesystem socket.
        for entry in std::fs::read_dir(directory.path()).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_socket() {
                std::os::unix::fs::symlink(
                    entry.path(),
                    forged_directory.path().join(entry.file_name()),
                )
                .unwrap();
            }
        }
    }
    published.publish(discovery.path()).unwrap();
    drop(EndpointClient::connect(&discovery).await.unwrap());

    // A separate discovery record names the genuine endpoint with another nonce.
    let forged = EndpointRecord::new(
        published.name().clone(),
        published.account().clone(),
        published.process(),
        published.project().clone(),
    )
    .unwrap();
    assert_ne!(forged, published);
    forged.publish(discovery.path()).unwrap();

    let error = EndpointClient::connect(&discovery).await.unwrap_err();

    assert!(
        matches!(error, TransportError::AssociationNotVerified { .. }),
        "{error:?}"
    );
    assert_eq!(
        EndpointRecord::read(endpoint_in(directory.path()).path()).unwrap(),
        published
    );
    daemon.stop().await;
}

#[tokio::test]
async fn two_runs_publish_two_different_unpredictable_names() {
    let first_directory = crate::support::private_directory();
    let second_directory = crate::support::private_directory();

    let first = DaemonEndpoint::bind(&endpoint_in(first_directory.path())).unwrap();
    let second = DaemonEndpoint::bind(&endpoint_in(second_directory.path())).unwrap();

    assert_ne!(first.record().name(), second.record().name());
    assert!(first.record().name().as_str().starts_with("precision-"));
    assert_eq!(first.record().process(), std::process::id());
}

#[tokio::test]
async fn the_published_record_is_the_one_of_the_bound_endpoint() {
    let directory = crate::support::private_directory();

    let endpoint = DaemonEndpoint::bind(&endpoint_in(directory.path())).unwrap();

    let published = EndpointRecord::read(endpoint_in(directory.path()).path()).unwrap();
    assert_eq!(&published, endpoint.record());
}
