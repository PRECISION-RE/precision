//! No request leaves on a connection whose daemon was not proven, the first one and every later one.

use std::path::Path;

use connectrpc::ConnectError;
use precision_contract::precision::project::v1::{GetStatusRequest, ProjectServiceClient};
use precision_transport::constants::IDENTITY_PATH;
use precision_transport::{
    AccountId, EndpointClient, EndpointName, EndpointRecord, ExchangeError, LocalTransport,
    TransportError,
};

use crate::constants::{GIVE_UP_AFTER, RESTARTED_SEQUENCE, SECOND_COPY_WAIT};
use crate::scripted_peer::{Script, ScriptedPeer};
use crate::support::{
    JOURNAL_SEQUENCE, RunningDaemon, config, endpoint_in, endpoint_transport, journal_sequence,
    record_folder,
};

/// The status over `transport`, as the answer or the failure the client gets.
async fn status(transport: &LocalTransport) -> Result<Option<u64>, ConnectError> {
    let client = ProjectServiceClient::new(transport.clone(), config());
    let response = tokio::time::timeout(
        GIVE_UP_AFTER,
        client.get_status(GetStatusRequest::default()),
    )
    .await
    .expect("the client is still waiting for an answer")?;
    Ok(response.into_owned().journal_sequence)
}

/// What the failure `error` says became of the request.
fn fate(error: &ConnectError) -> &ExchangeError {
    std::error::Error::source(error)
        .and_then(|source| source.downcast_ref::<ExchangeError>())
        .unwrap_or_else(|| panic!("the failure does not say what became of the request: {error:?}"))
}

/// A record for a fresh name, published in `directory` with nothing listening yet.
fn publish_record(directory: &Path) -> EndpointRecord {
    let record = EndpointRecord::new(
        EndpointName::generate().unwrap(),
        AccountId::current().unwrap(),
        1,
    )
    .unwrap();
    record.publish(&record_folder(directory)).unwrap();
    record
}

/// What a client is told when what answers under `script` is not its daemon, and what that received.
async fn refusal(script: Script) -> (TransportError, Vec<String>) {
    let directory = crate::support::private_directory();
    let record = publish_record(directory.path());
    let peer = ScriptedPeer::listen(directory.path(), record.name(), script).await;

    let error = tokio::time::timeout(
        GIVE_UP_AFTER,
        EndpointClient::connect(&endpoint_in(directory.path())),
    )
    .await
    .expect("the client is still waiting for a proof")
    .unwrap_err();

    (error, peer.received())
}

/// A daemon that served one request of a client, then stopped: the record it had and the client that stays.
async fn served_then_stopped(directory: &Path) -> (EndpointRecord, LocalTransport) {
    let daemon = RunningDaemon::start(directory);
    let record = EndpointRecord::read(endpoint_in(directory).path()).unwrap();
    let transport = endpoint_transport(directory).await;
    assert_eq!(
        journal_sequence(transport.clone()).await,
        Some(JOURNAL_SEQUENCE)
    );
    daemon.stop().await;
    (record, transport)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_sends_nothing_to_a_stranger_that_takes_the_name() {
    let directory = crate::support::private_directory();
    let (record, transport) = served_then_stopped(directory.path()).await;
    let stranger = ScriptedPeer::listen(directory.path(), record.name(), Script::Stranger).await;

    let outcome = status(&transport).await;

    assert_eq!(stranger.requests_of_the_product(), Vec::<String>::new());
    assert!(outcome.is_err(), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_left_behind_leads_to_a_stranger_that_gets_the_challenge_alone() {
    let directory = crate::support::private_directory();
    let (record, transport) = served_then_stopped(directory.path()).await;
    // A killed daemon leaves its record.
    record
        .publish(endpoint_in(directory.path()).path())
        .unwrap();
    let stranger = ScriptedPeer::listen(directory.path(), record.name(), Script::Stranger).await;

    let outcome = status(&transport).await;

    assert_eq!(stranger.received(), [IDENTITY_PATH]);
    assert!(outcome.is_err(), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_before_the_first_connection_gets_the_challenge_alone() {
    let (error, received) = refusal(Script::Stranger).await;

    assert!(
        matches!(error, TransportError::AssociationNotVerified { .. }),
        "{error:?}"
    );
    assert_eq!(received, [IDENTITY_PATH]);
}

#[tokio::test(start_paused = true)]
async fn a_stranger_that_never_answers_the_challenge_is_given_up() {
    let (error, _received) = refusal(Script::Silent).await;

    assert!(error.to_string().contains("did not prove"), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proof_longer_than_a_proof_is_refused_without_being_collected() {
    let (error, _received) = refusal(Script::Flood).await;

    assert!(
        matches!(error, TransportError::AssociationNotVerified { .. }),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_closed_during_the_proof_is_an_unreachable_endpoint() {
    let (error, _received) = refusal(Script::HangUp).await;

    assert!(
        matches!(error, TransportError::EndpointUnreachable { .. }),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_daemon_is_reached_by_the_next_request() {
    let directory = crate::support::private_directory();
    let (_record, transport) = served_then_stopped(directory.path()).await;
    let restarted = RunningDaemon::start_answering(directory.path(), RESTARTED_SEQUENCE);

    let outcome = status(&transport).await;

    restarted.stop().await;
    assert_eq!(outcome.unwrap(), Some(RESTARTED_SEQUENCE));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_with_no_daemon_left_says_that_no_daemon_serves() {
    let directory = crate::support::private_directory();
    let (_record, transport) = served_then_stopped(directory.path()).await;

    let error = status(&transport).await.unwrap_err();

    assert!(
        error.to_string().contains("no daemon serves the project"),
        "{error}"
    );
    assert!(
        matches!(fate(&error), ExchangeError::NotConnected(cause)
            if matches!(**cause, TransportError::NoDaemon { .. })),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_whose_answer_is_lost_reaches_the_daemon_once() {
    let directory = crate::support::private_directory();
    let record = publish_record(directory.path());
    let script = Script::DiesOnTheRequest(record.clone());
    let daemon = ScriptedPeer::listen(directory.path(), record.name(), script).await;
    let transport = endpoint_transport(directory.path()).await;

    let error = status(&transport).await.unwrap_err();

    assert!(fate(&error).was_sent(), "{error:?}");
    assert_eq!(error.code, connectrpc::ErrorCode::Unknown);
    // Time for a second copy of the request to arrive, were one sent.
    tokio::time::sleep(SECOND_COPY_WAIT).await;
    assert_eq!(daemon.requests_of_the_product().len(), 1);
}
