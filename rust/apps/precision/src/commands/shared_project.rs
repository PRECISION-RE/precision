use std::future::Future;

use precision_api::{BodylessRefusalService, SwitchableDispatcher};
use precision_project::CheckpointOutcome;
use precision_resource_bounds::ResourceBounds;
use precision_transport::DaemonEndpoint;
use tokio::sync::oneshot;

use crate::application::Application;
use crate::arguments::GlobalArguments;
use crate::composition::Access;
use crate::constants::CHECKPOINT_CHECK_INTERVAL;
use crate::error::ApplicationError;
use crate::output;

#[cfg(all(test, feature = "mcp"))]
mod tests;

/// A local endpoint for the project that the daemon or the MCP session already owns.
/// Both frontends drain clients and join any active checkpoint before releasing the writer.
pub(super) struct SharedProject<'a> {
    pub(super) endpoint: DaemonEndpoint,
    access: &'a Access,
    service: BodylessRefusalService<SwitchableDispatcher>,
    bounds: &'a ResourceBounds,
}

impl<'a> SharedProject<'a> {
    /// A client uses the existing owner's endpoint and never publishes another record.
    pub(super) fn bind(
        access: &'a Access,
        globals: &'a GlobalArguments,
    ) -> Result<Option<Self>, ApplicationError> {
        let Some(service) = access.local_service() else {
            return Ok(None);
        };
        Ok(Some(Self {
            endpoint: DaemonEndpoint::bind(&globals.endpoint_directory()?)?,
            access,
            service,
            bounds: globals.settings.bounds(),
        }))
    }

    pub(super) async fn serve_until(
        self,
        shutdown: impl Future<Output = ()> + Send,
    ) -> Result<(), ApplicationError> {
        let access = self.access;
        Self::with_checkpoints(self.listen(shutdown), |ending| {
            Self::checkpoints(access, ending)
        })
        .await
    }

    async fn listen(
        self,
        shutdown: impl Future<Output = ()> + Send,
    ) -> Result<(), ApplicationError> {
        self.endpoint
            .serve(self.service, self.bounds, shutdown)
            .await
            .map_err(ApplicationError::from)
    }

    /// The owner stays active until stdio has closed and the listener has drained its clients.
    #[cfg(feature = "mcp")]
    pub(super) async fn serve_stdio(
        self,
        protocol: impl Future<Output = Result<(), ApplicationError>>,
    ) -> Result<(), ApplicationError> {
        let access = self.access;
        Self::share(
            protocol,
            |closing| {
                self.listen(async {
                    let _ = closing.await;
                })
            },
            |ending| Self::checkpoints(access, ending),
        )
        .await
    }

    #[cfg(feature = "mcp")]
    async fn share(
        protocol: impl Future<Output = Result<(), ApplicationError>>,
        listen: impl AsyncFnOnce(oneshot::Receiver<()>) -> Result<(), ApplicationError>,
        checkpoints: impl AsyncFnOnce(oneshot::Receiver<()>),
    ) -> Result<(), ApplicationError> {
        let (closed, closing) = oneshot::channel::<()>();
        let stdio = async {
            let result = protocol.await;
            drop(closed);
            result
        };
        let clients = async {
            let result = listen(closing).await;
            if let Err(cause) = &result {
                output::failure(&Application::describe(cause));
                output::notice(
                    "The local listener stopped. An open MCP session can continue on standard input.",
                );
            }
            result
        };
        Self::with_checkpoints(
            async {
                let (outcome, listener_result) = tokio::join!(stdio, clients);
                outcome.and(listener_result)
            },
            checkpoints,
        )
        .await
    }

    async fn with_checkpoints(
        session: impl Future<Output = Result<(), ApplicationError>>,
        checkpoints: impl AsyncFnOnce(oneshot::Receiver<()>),
    ) -> Result<(), ApplicationError> {
        let (finished, ending) = oneshot::channel::<()>();
        let owner = async {
            let result = session.await;
            drop(finished);
            result
        };
        let (outcome, ()) = tokio::join!(owner, checkpoints(ending));
        outcome
    }

    /// The project can become available during this session after a store layout lift.
    /// Once started, a blocking checkpoint must finish before the final session checkpoint.
    async fn checkpoints(access: &Access, mut ending: oneshot::Receiver<()>) {
        let mut interval = tokio::time::interval(CHECKPOINT_CHECK_INTERVAL);
        loop {
            tokio::select! {
                biased;
                _ = &mut ending => return,
                _ = interval.tick() => {}
            }
            let Some(worker) = access.operations() else {
                continue;
            };
            let outcome = tokio::task::spawn_blocking(move || worker.checkpoint_if_due()).await;
            match outcome {
                Ok(Ok(CheckpointOutcome::NothingPending | CheckpointOutcome::Recorded(_))) => {}
                Ok(Ok(CheckpointOutcome::Postponed(operation))) => output::notice(&format!(
                    "checkpoint postponed ({operation}). Entries wait in the journal"
                )),
                Ok(Err(error)) => {
                    output::failure(&Application::describe(&ApplicationError::Checkpoint(error)));
                }
                Err(error) => output::failure(&Application::describe(
                    &ApplicationError::CheckpointTask(error),
                )),
            }
        }
    }
}
