use connectrpc::ConnectError;
use precision_operations::Operations;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::sync::Arc;

use crate::tasks::TaskRuntime;

pub(super) fn server_cancellation() -> ConnectError {
    ConnectError::canceled(crate::response::SERVER_CANCELLATION_MESSAGE)
}

pub(super) fn complete_projection<T, E>(
    projection: std::ops::ControlFlow<(), Result<T, E>>,
) -> Result<std::ops::ControlFlow<(), T>, E> {
    match projection {
        std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
        std::ops::ControlFlow::Continue(value) => value.map(std::ops::ControlFlow::Continue),
    }
}

/// What every service of the API shares: the operations and the runtime of the long operations.
#[derive(Debug)]
pub struct ApiState<S: Store, V: VersionControl> {
    operations: Arc<Operations<S, V>>,
    tasks: TaskRuntime,
}

impl<S, V> ApiState<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    /// The state over `operations` with a runtime that runs no task yet.
    #[must_use]
    pub fn new(operations: Arc<Operations<S, V>>) -> Self {
        Self {
            operations,
            tasks: TaskRuntime::new(),
        }
    }

    /// The operations.
    #[must_use]
    pub const fn operations(&self) -> &Arc<Operations<S, V>> {
        &self.operations
    }

    /// The runtime of the long operations.
    #[must_use]
    pub const fn tasks(&self) -> &TaskRuntime {
        &self.tasks
    }

    /// Runs `work` on a thread of its own and waits for it without blocking the thread that polls.
    ///
    /// Synchronous operations run outside the connection's polling thread.
    /// Thread failures yield generic internal responses with full server diagnostics.
    ///
    /// # Errors
    ///
    /// The error `work` returns, or an `internal` error when the thread cannot run it to the end.
    pub async fn blocking<T, F>(&self, work: F) -> Result<T, ConnectError>
    where
        T: Send + 'static,
        F: FnOnce(&Operations<S, V>) -> Result<T, ConnectError> + Send + 'static,
    {
        self.blocking_owned(move |operations| work(&operations))
            .await
    }

    /// Resolves a completed worker value or a server-stopped operation.
    ///
    /// # Errors
    /// The original worker error or the server's canceled disposition.
    pub(crate) async fn blocking_stoppable<T, F>(&self, work: F) -> Result<T, ConnectError>
    where
        T: Send + 'static,
        F: FnOnce(&Operations<S, V>) -> Result<std::ops::ControlFlow<(), T>, ConnectError>
            + Send
            + 'static,
    {
        match self.blocking(work).await? {
            std::ops::ControlFlow::Continue(value) => Ok(value),
            std::ops::ControlFlow::Break(()) => Err(server_cancellation()),
        }
    }

    /// Runs synchronous work with the original operations owner on its worker thread.
    pub(crate) async fn blocking_owned<T, F>(&self, work: F) -> Result<T, ConnectError>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Operations<S, V>>) -> Result<T, ConnectError> + Send + 'static,
    {
        let operations = Arc::clone(&self.operations);
        super::blocking_call::blocking_call(move || work(operations)).await
    }
}
