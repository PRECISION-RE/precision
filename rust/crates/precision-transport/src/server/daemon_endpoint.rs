use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use http::{Request, Response};
use hyper::body::{Body, Incoming};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use interprocess::local_socket::tokio::Listener;
use interprocess::local_socket::traits::tokio::Listener as _;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use tokio::sync::{Semaphore, watch};
use tokio::task::{JoinError, JoinSet};
use tower::Service;
use tower_http::BoxError;

use super::contained_service::contain_panics;
use super::identity_service::IdentityService;
use super::peer_identity::PeerIdentity;
use crate::constants::{
    ACCEPT_RETRY_PAUSE, DRAIN_TIMEOUT, HEADER_READ_TIMEOUT, KEEP_ALIVE_INTERVAL,
    KEEP_ALIVE_TIMEOUT, MAX_CONSECUTIVE_ACCEPT_ERRORS,
};
use crate::endpoint::{AccountId, EndpointDirectory, EndpointName, EndpointRecord};
use crate::error::TransportError;
use crate::platform;

/// The endpoint a daemon listens on: bound, then published.
///
/// The name is drawn at random for each run, the endpoint is bound before its record is published, and the record
/// is removed when the endpoint is dropped, so the record only ever names an endpoint its writer holds.
#[derive(Debug)]
pub struct DaemonEndpoint {
    listener: Listener,
    record: Arc<EndpointRecord>,
    /// Where the record is, removed with the endpoint.
    folder: PathBuf,
    #[cfg(windows)]
    _directory_guards: Vec<std::fs::File>,
    #[cfg(windows)]
    record_guard: Option<std::fs::File>,
}

impl DaemonEndpoint {
    /// Binds a fresh endpoint and publishes its record, creating missing directories.
    ///
    /// Requires a Tokio runtime.
    /// Binding and publication failures return before a serving endpoint is returned.
    ///
    /// # Errors
    ///
    /// [`TransportError`] naming the step that failed.
    pub fn bind(directory: &EndpointDirectory) -> Result<Self, TransportError> {
        #[cfg(windows)]
        let directory_guards = directory.prepare_guarded()?;
        #[cfg(not(windows))]
        directory.prepare()?;
        let account = AccountId::current()?;
        let name = EndpointName::generate()?;
        let bind_error = |source| TransportError::Bind {
            name: name.to_string(),
            source,
        };
        let local =
            platform::local_name(directory.socket_directory(), &name).map_err(bind_error)?;
        let listener = platform::listener_options(local, &account)?
            .create_tokio()
            .map_err(bind_error)?;
        let record = EndpointRecord::new(
            name.clone(),
            account,
            std::process::id(),
            directory.project().clone(),
        )?;
        #[cfg(windows)]
        let record_guard = record.publish_guarded(directory)?;
        #[cfg(not(windows))]
        record.publish(directory.path())?;
        Ok(Self {
            listener,
            record: Arc::new(record),
            folder: directory.path().to_path_buf(),
            #[cfg(windows)]
            _directory_guards: directory_guards,
            #[cfg(windows)]
            record_guard: Some(record_guard),
        })
    }

    /// The record the endpoint published.
    #[must_use]
    pub fn record(&self) -> &EndpointRecord {
        &self.record
    }

    /// Serves `service` on the endpoint until `shutdown` completes, then lets the connections finish.
    ///
    /// Every connection speaks HTTP/1.1 or HTTP/2 without a prior upgrade. A handler that panics yields a typed
    /// error response and the connection stays up. The connections served at once are bounded by the queue length
    /// of `bounds`. A failed accept is logged and the loop goes on, up to a bound of failures in a row.
    ///
    /// # Errors
    ///
    /// [`TransportError::Accept`] when the listener keeps failing.
    pub async fn serve<S, B>(
        self,
        service: S,
        bounds: &ResourceBounds,
        shutdown: impl Future<Output = ()> + Send,
    ) -> Result<(), TransportError>
    where
        S: Service<Request<Incoming>, Response = Response<B>> + Clone + Send + 'static,
        S::Future: Send + 'static,
        S::Error: Into<BoxError> + Send + 'static,
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<BoxError>,
    {
        let builder = Arc::new(connection_builder());
        let permits =
            usize::try_from(bounds.limit(ResourceBound::QueueLength)).unwrap_or(usize::MAX);
        let limit = Arc::new(Semaphore::new(permits.min(Semaphore::MAX_PERMITS)));
        let (drain_signal, drain_listener) = watch::channel(false);
        let mut connections = JoinSet::new();
        let mut consecutive_errors = 0_u32;
        tokio::pin!(shutdown);
        let outcome = loop {
            reap_completed_connections(&mut connections);
            let permit = tokio::select! {
                biased;
                () = &mut shutdown => break Ok(()),
                completed = connections.join_next(), if !connections.is_empty() => {
                    if let Some(completed) = completed {
                        log_connection_task_end(completed);
                    }
                    continue;
                },
                permit = Arc::clone(&limit).acquire_owned() => match permit {
                    Ok(permit) => permit,
                    Err(_closed) => break Ok(()),
                },
            };
            let stream = tokio::select! {
                biased;
                () = &mut shutdown => break Ok(()),
                completed = connections.join_next(), if !connections.is_empty() => {
                    if let Some(completed) = completed {
                        log_connection_task_end(completed);
                    }
                    continue;
                },
                accepted = self.listener.accept() => accepted,
            };
            let stream = match stream {
                Ok(stream) => {
                    consecutive_errors = 0;
                    stream
                }
                Err(source) => {
                    consecutive_errors += 1;
                    tracing::warn!(error = %source, "the endpoint failed to accept a connection");
                    if consecutive_errors >= MAX_CONSECUTIVE_ACCEPT_ERRORS {
                        break Err(TransportError::Accept { source });
                    }
                    tokio::time::sleep(ACCEPT_RETRY_PAUSE).await;
                    continue;
                }
            };
            let served = IdentityService::new(
                contain_panics(service.clone()),
                Arc::clone(&self.record),
                PeerIdentity::of(&stream),
            );
            let builder = Arc::clone(&builder);
            let mut drain = drain_listener.clone();
            connections.spawn(async move {
                let _permit = permit;
                let connection = builder
                    .serve_connection(TokioIo::new(stream), TowerToHyperService::new(served));
                tokio::pin!(connection);
                tokio::select! {
                    result = connection.as_mut() => log_connection_end(result),
                    _changed = drain.changed() => {
                        connection.as_mut().graceful_shutdown();
                        log_connection_end(connection.await);
                    }
                }
            });
        };
        drain_signal.send_replace(true);
        drain_connections(&mut connections).await;
        outcome
    }
}

impl Drop for DaemonEndpoint {
    fn drop(&mut self) {
        #[cfg(windows)]
        drop(self.record_guard.take());
        if let Err(error) = EndpointRecord::remove(&self.folder) {
            tracing::warn!(%error, "the endpoint record could not be removed");
        }
    }
}

/// The builder of the connections: HTTP/1.1 and HTTP/2 on one endpoint, with timers for the header read and the
/// keep-alive.
fn connection_builder() -> Builder<TokioExecutor> {
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT);
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(KEEP_ALIVE_INTERVAL)
        .keep_alive_timeout(KEEP_ALIVE_TIMEOUT);
    builder
}

/// Waits for the connections to finish, and aborts what is left when the drain time is over.
async fn drain_connections(connections: &mut JoinSet<()>) {
    let drained = tokio::time::timeout(DRAIN_TIMEOUT, async {
        while let Some(completed) = connections.join_next().await {
            log_connection_task_end(completed);
        }
    })
    .await;
    if drained.is_err() {
        tracing::warn!("connections were still open when the drain time was over");
        connections.abort_all();
    }
}

fn log_connection_end(result: Result<(), BoxError>) {
    if let Err(error) = result {
        tracing::debug!(%error, "a connection ended with an error");
    }
}

/// Releases completed connection tasks before accepting more connections.
fn reap_completed_connections(connections: &mut JoinSet<()>) {
    while let Some(completed) = connections.try_join_next() {
        log_connection_task_end(completed);
    }
}

fn log_connection_task_end(completed: Result<(), JoinError>) {
    if let Err(error) = completed {
        tracing::warn!(%error, "a connection task failed");
    }
}

#[cfg(test)]
mod tests {
    use tokio::task::JoinSet;

    use super::reap_completed_connections;

    #[tokio::test]
    async fn sequential_completed_connections_do_not_accumulate_tracking() {
        let mut connections = JoinSet::new();
        for _ in 0..256 {
            let (completed, completion) = tokio::sync::oneshot::channel();
            connections.spawn(async move {
                completed.send(()).unwrap();
            });
            completion.await.unwrap();
            tokio::task::yield_now().await;

            reap_completed_connections(&mut connections);

            assert!(connections.is_empty());
        }
    }
}
