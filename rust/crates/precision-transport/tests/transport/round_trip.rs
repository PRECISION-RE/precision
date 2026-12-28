//! Each Connect JSON, protobuf and gRPC response is identical over local and in-process transports.

use connectrpc::{CodecFormat, Protocol};
use precision_contract::precision::project::v1::{GetStatusRequest, ProjectServiceClient};

use crate::support::{
    JOURNAL_SEQUENCE, RunningDaemon, config, endpoint_transport, in_process_transport,
    journal_sequence, raw_connect_json,
};

const STATUS_PATH: &str = "/precision.project.v1.ProjectService/GetStatus";

#[tokio::test]
async fn the_endpoint_answers_every_protocol_and_codec_with_the_same_status() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    let transport = endpoint_transport(directory.path()).await;

    for protocol in [Protocol::Connect, Protocol::Grpc] {
        for format in [CodecFormat::Proto, CodecFormat::Json] {
            let client = ProjectServiceClient::new(
                transport.clone(),
                config().with_protocol(protocol).with_codec_format(format),
            );

            let response = client
                .get_status(GetStatusRequest::default())
                .await
                .unwrap();

            assert_eq!(
                response.into_owned().journal_sequence,
                Some(JOURNAL_SEQUENCE),
                "{protocol:?} {format:?}"
            );
        }
    }
    daemon.stop().await;
}

#[tokio::test]
async fn the_in_process_transport_answers_every_protocol_and_codec_with_the_same_status() {
    let transport = in_process_transport();

    for protocol in [Protocol::Connect, Protocol::Grpc] {
        for format in [CodecFormat::Proto, CodecFormat::Json] {
            let client = ProjectServiceClient::new(
                transport.clone(),
                config().with_protocol(protocol).with_codec_format(format),
            );

            let response = client
                .get_status(GetStatusRequest::default())
                .await
                .unwrap();

            assert_eq!(
                response.into_owned().journal_sequence,
                Some(JOURNAL_SEQUENCE),
                "{protocol:?} {format:?}"
            );
        }
    }
}

#[tokio::test]
async fn the_endpoint_and_the_process_return_the_same_bytes_for_the_same_request() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    let over_endpoint = endpoint_transport(directory.path()).await;
    let in_process = in_process_transport();

    let from_endpoint = raw_connect_json(&over_endpoint, STATUS_PATH, "{}").await;
    let from_process = raw_connect_json(&in_process, STATUS_PATH, "{}").await;

    assert_eq!(from_endpoint.0, http::StatusCode::OK);
    assert_eq!(from_endpoint, from_process);
    assert_eq!(
        String::from_utf8(from_process.1.to_vec()).unwrap(),
        format!(r#"{{"journalSequence":"{JOURNAL_SEQUENCE}"}}"#)
    );
    daemon.stop().await;
}

#[tokio::test]
async fn several_clients_use_the_endpoint_at_once() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());
    let mut calls = Vec::new();
    for _ in 0..8 {
        let transport = endpoint_transport(directory.path()).await;
        calls.push(tokio::spawn(journal_sequence(transport)));
    }

    for call in calls {
        assert_eq!(call.await.unwrap(), Some(JOURNAL_SEQUENCE));
    }
    daemon.stop().await;
}

#[tokio::test]
async fn the_endpoint_keeps_accepting_after_clients_come_and_go() {
    let directory = crate::support::private_directory();
    let daemon = RunningDaemon::start(directory.path());

    for _ in 0..5 {
        let transport = endpoint_transport(directory.path()).await;
        assert_eq!(journal_sequence(transport).await, Some(JOURNAL_SEQUENCE));
    }
    daemon.stop().await;
}
