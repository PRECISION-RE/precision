use std::sync::Arc;

use connectrpc::ConnectError;
use precision_transport::{ExchangeError, TransportError};

use super::CallFailure;

#[test]
fn a_request_that_never_left_says_so_once_with_its_cause() {
    let cause = TransportError::NoDaemon {
        path: "endpoint.json".into(),
    };
    let exchange = ExchangeError::NotConnected(Arc::new(cause));

    let failure = CallFailure::from(ConnectError::unavailable("lost").with_source(exchange));

    assert!(matches!(failure, CallFailure::NotSent(_)), "{failure:?}");
    assert_eq!(failure.code(), "unavailable");
    assert_eq!(
        failure.account().unwrap(),
        "the request was not sent: no daemon serves the project for this account: no endpoint is published at endpoint.json"
    );
}

#[test]
fn a_failure_that_says_nothing_of_the_request_is_not_read_as_unsent() {
    let failure = CallFailure::from(ConnectError::unavailable("connection closed"));

    assert!(matches!(failure, CallFailure::Transport(_)), "{failure:?}");
    assert_eq!(failure.code(), "unknown");
    assert!(
        failure.account().unwrap().contains("may have been made"),
        "{failure:?}"
    );
}

#[test]
fn the_code_and_an_optional_remote_message_stay_separate() {
    for message in [None, Some("unknown input".to_owned())] {
        let failure = CallFailure::Remote {
            status: http::StatusCode::NOT_FOUND,
            code: "not_found".to_owned(),
            message: message.clone(),
            remedy: Some("review the input".to_owned()),
        };
        assert_eq!(failure.account(), message);
        assert_eq!(failure.remedy(), Some("review the input"));
        assert_eq!(failure.to_string().matches("not_found").count(), 1);
    }
}

#[test]
fn a_cut_response_has_its_own_warning_and_keeps_the_native_cause() {
    let failure = CallFailure::from(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
    let detail = failure.account().unwrap();
    assert_eq!(failure.code(), "unknown");
    assert!(detail.contains("cut short"), "{detail}");
    assert!(detail.contains("may have been made"), "{detail}");
    assert!(!detail.starts_with(failure.code()), "{detail}");
}
