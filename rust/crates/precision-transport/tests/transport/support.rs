//! A small service, a running daemon endpoint and the clients the tests call it with.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use connectrpc::client::{ClientConfig, ClientTransport, full_body};
use connectrpc::{ConnectRpcService, Router, ServiceResult};
use http::{Method, Request, Response};
use http_body_util::BodyExt;
use precision_contract::precision::project::v1::{
    CheckpointRequest, CheckpointResponse, GetStatusRequest, GetStatusResponse, ProjectService,
    ProjectServiceClient,
};
use precision_resource_bounds::ResourceBounds;
use precision_transport::{
    AccountId, DaemonEndpoint, EndpointClient, EndpointDirectory, EndpointName, EndpointRecord,
    LocalTransport, PeerIdentity,
};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::constants::{NO_PEER, REPORT_PEER_HEADER};

/// An explicit endpoint directory has to be private under the caller's ordinary creation mask.
pub(crate) fn private_directory() -> tempfile::TempDir {
    let builder = &mut tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        use precision_transport::constants::OWNER_ONLY_DIRECTORY_MODE;

        builder.permissions(std::fs::Permissions::from_mode(OWNER_ONLY_DIRECTORY_MODE));
    }
    builder.tempdir().unwrap()
}

/// The folder of a project kept in the chosen folder `folder`, which stands for the project too.
pub(crate) fn endpoint_in(folder: &Path) -> EndpointDirectory {
    EndpointDirectory::chosen(folder, folder).unwrap()
}

/// The folder of the record of [`endpoint_in`], made as a daemon makes it before it publishes.
pub(crate) fn record_folder(folder: &Path) -> PathBuf {
    let directory = endpoint_in(folder);
    directory.prepare().unwrap();
    directory.path().to_path_buf()
}

/// A record of a fresh endpoint of the project of `directory`, published by nobody yet.
pub(crate) fn record_of(directory: &EndpointDirectory, account: AccountId) -> EndpointRecord {
    EndpointRecord::new(
        EndpointName::generate().unwrap(),
        account,
        1,
        directory.project().clone(),
    )
    .unwrap()
}

/// Journal sequence the status handler answers.
pub(crate) const JOURNAL_SEQUENCE: u64 = 7;

/// Message of the panic of the checkpoint handler.
pub(crate) const PANIC_MESSAGE: &str = "the checkpoint handler panics on purpose";

/// A service whose status answers a fixed sequence and whose checkpoint panics.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Handlers {
    journal_sequence: u64,
}

#[allow(
    refining_impl_trait,
    reason = "the guide form of a handler is an async fn, whose signature refines the generated trait's"
)]
impl ProjectService for Handlers {
    async fn checkpoint(
        &self,
        _context: connectrpc::RequestContext,
        _request: connectrpc::ServiceRequest<'_, CheckpointRequest>,
    ) -> ServiceResult<CheckpointResponse> {
        panic!("{PANIC_MESSAGE}");
    }

    fn get_status(
        &self,
        context: connectrpc::RequestContext,
        _request: connectrpc::ServiceRequest<'_, GetStatusRequest>,
    ) -> impl Future<Output = ServiceResult<GetStatusResponse>> + Send {
        let peer = context.headers().contains_key(REPORT_PEER_HEADER).then(|| {
            context
                .extensions()
                .get::<PeerIdentity>()
                .and_then(PeerIdentity::process)
                .map_or_else(|| NO_PEER.to_owned(), |process| process.to_string())
        });
        std::future::ready(Ok(GetStatusResponse {
            journal_sequence: Some(self.journal_sequence),
            branch_tip: peer,
            ..GetStatusResponse::default()
        }
        .into()))
    }
}

/// The Connect service over the handlers.
pub(crate) fn service() -> ConnectRpcService<Router> {
    service_answering(JOURNAL_SEQUENCE)
}

/// The Connect service over handlers whose status answers `journal_sequence`.
fn service_answering(journal_sequence: u64) -> ConnectRpcService<Router> {
    let handlers = Handlers { journal_sequence };
    ConnectRpcService::new(Router::new().add_service(std::sync::Arc::new(handlers)))
}

/// A daemon serving [`service`] on a fresh endpoint of `directory`.
pub(crate) struct RunningDaemon {
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Result<(), precision_transport::TransportError>>>,
}

impl RunningDaemon {
    /// Binds the endpoint, publishes it, and serves until [`RunningDaemon::stop`].
    pub(crate) fn start(directory: &Path) -> Self {
        Self::start_in(&endpoint_in(directory))
    }

    /// Binds the endpoint, publishes it in `directory`, and serves until [`RunningDaemon::stop`].
    pub(crate) fn start_in(directory: &EndpointDirectory) -> Self {
        Self::serve(directory, service())
    }

    /// [`RunningDaemon::start`] for a daemon whose status answers `journal_sequence`.
    pub(crate) fn start_answering(directory: &Path, journal_sequence: u64) -> Self {
        Self::start_answering_in(&endpoint_in(directory), journal_sequence)
    }

    /// [`RunningDaemon::start_in`] for a daemon whose status answers `journal_sequence`.
    pub(crate) fn start_answering_in(directory: &EndpointDirectory, journal_sequence: u64) -> Self {
        Self::serve(directory, service_answering(journal_sequence))
    }

    fn serve(directory: &EndpointDirectory, served: ConnectRpcService<Router>) -> Self {
        let endpoint = DaemonEndpoint::bind(directory).unwrap();
        let (shutdown, signal) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            endpoint
                .serve(served, &ResourceBounds::default(), async {
                    drop(signal.await);
                })
                .await
        });
        Self {
            shutdown: Some(shutdown),
            task: Some(task),
        }
    }

    /// Asks the daemon to stop and waits for it to finish.
    pub(crate) async fn stop(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            shutdown.send(()).ok();
        }
        self.task.take().unwrap().await.unwrap().unwrap();
    }
}

impl Drop for RunningDaemon {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// A transport to the daemon whose record is published in `directory`.
pub(crate) async fn endpoint_transport(directory: &Path) -> LocalTransport {
    EndpointClient::connect(&endpoint_in(directory))
        .await
        .unwrap()
}

/// A transport that calls [`service`] in this process.
pub(crate) fn in_process_transport() -> LocalTransport {
    LocalTransport::in_process(service())
}

/// The client configuration of the tests.
pub(crate) fn config() -> ClientConfig {
    ClientConfig::new("http://localhost".parse().unwrap())
}

/// The status as `transport` returns it.
pub(crate) async fn journal_sequence(transport: LocalTransport) -> Option<u64> {
    let client = ProjectServiceClient::new(transport, config());
    let response = client
        .get_status(GetStatusRequest::default())
        .await
        .unwrap();
    response.into_owned().journal_sequence
}

/// The peer the status handler saw for a call over `transport`: the process number, or [`NO_PEER`].
pub(crate) async fn peer_seen(transport: LocalTransport) -> Option<String> {
    let client = ProjectServiceClient::new(
        transport,
        config().with_default_header(
            http::HeaderName::from_static(REPORT_PEER_HEADER),
            http::HeaderValue::from_static("yes"),
        ),
    );
    let response = client
        .get_status(GetStatusRequest::default())
        .await
        .unwrap();
    response.into_owned().branch_tip
}

/// The raw body `transport` returns for a Connect call of `path` with the JSON `request`.
pub(crate) async fn raw_connect_json(
    transport: &LocalTransport,
    path: &str,
    request: &str,
) -> (http::StatusCode, Bytes) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("http://localhost{path}"))
        .header("content-type", "application/json")
        .body(full_body(Bytes::from(request.to_owned())))
        .unwrap();
    let response: Response<_> = transport.send(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body)
}

#[cfg(test)]
mod lifecycle_tests {
    use super::RunningDaemon;

    #[tokio::test]
    async fn dropping_the_owner_releases_the_serving_task() {
        let directory = crate::support::private_directory();
        let mut daemon = RunningDaemon::start(directory.path());
        let task = daemon.task.take().unwrap();
        drop(daemon);
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn assertion_unwind_is_followed_by_observed_daemon_stop() {
        let directory = crate::support::private_directory();
        let daemon = RunningDaemon::start(directory.path());
        let task = daemon.task.as_ref().unwrap().abort_handle();
        let assertion = std::panic::catch_unwind(|| panic!("fixture assertion"));
        daemon.stop().await;
        assert!(assertion.is_err());
        assert!(task.is_finished());
    }
}
