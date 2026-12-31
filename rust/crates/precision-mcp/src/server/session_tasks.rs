use std::thread;

use connectrpc::{ConnectError, ErrorCode};
use precision_api::constants::CANCELLED_CALL_MESSAGE;
use precision_api::{RawCall, TaskRuntime, TaskSnapshot, TaskTransport};
use precision_attribution::AttributionRecord;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use rmcp::ErrorData as McpError;
use rmcp::model::{CreateTaskResult, GetTaskResult};
use tokio::runtime::{Handle, RuntimeFlavor};

use super::budgeted_call::BudgetedCall;
use super::task_view::TaskView;
use crate::catalog::CatalogTool;
use crate::constants::{FIRST_CANCELLATION_PAUSE, LONGEST_CANCELLATION_PAUSE, NOT_FOUND_CODE};

/// The tasks of one session of the server.
///
/// The session runs them, answers `tasks/get` and ends them with itself.
/// The daemon follows their calls, so that a cancellation reaches the work.
#[derive(Debug)]
pub(super) struct SessionTasks {
    runtime: TaskRuntime,
    transport: LocalTransport,
    /// Who asks the daemon to cancel a call.
    who: AttributionRecord,
    bounds: ResourceBounds,
}

impl SessionTasks {
    pub(super) fn new(
        transport: LocalTransport,
        who: AttributionRecord,
        bounds: ResourceBounds,
    ) -> Self {
        Self {
            runtime: TaskRuntime::new(),
            transport,
            who,
            bounds,
        }
    }

    /// Starts the call of `entry` as a task and returns the seed of the task.
    pub(super) fn start(
        &self,
        entry: &CatalogTool,
        who: AttributionRecord,
        body: String,
    ) -> Result<CreateTaskResult, McpError> {
        let transport = self.transport.clone();
        let bounds = self.bounds;
        let entry = entry.clone();
        let handle = Handle::current();
        let message = format!("{} is running", entry.tool().name);
        let snapshot = self
            .runtime
            .submit(&message, move |task_id, cancellation| {
                let transport = TaskTransport::new(transport, Some(task_id));
                let call = BudgetedCall {
                    entry: &entry,
                    transport: &transport,
                    who: &who,
                    bounds: &bounds,
                    cancellation: Some(cancellation),
                };
                let Some(result) = handle.block_on(call.answer(&body)) else {
                    return Err(ConnectError::canceled(CANCELLED_CALL_MESSAGE));
                };
                serde_json::to_string(&result).map_err(|error| {
                    ConnectError::new(
                        ErrorCode::Internal,
                        format!("the result of the call cannot be written: {error}"),
                    )
                })
            })
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        let seed = TaskView::seed(&snapshot)
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        Ok(CreateTaskResult::new(seed))
    }

    /// The task named `id` with the payload of its status.
    pub(super) fn state(&self, id: &str) -> Result<GetTaskResult, McpError> {
        let snapshot = self.runtime.get(id).ok_or_else(|| Self::unknown(id))?;
        let detailed = TaskView::detailed(&snapshot)
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        Ok(GetTaskResult::new(detailed))
    }

    /// Asks for the cancellation of the task named `id`, here and on the daemon that does its work.
    pub(super) fn cancel(&self, id: &str) -> Result<TaskSnapshot, McpError> {
        let snapshot = self.runtime.cancel(id).map_err(|_| Self::unknown(id))?;
        if !snapshot.status().is_final() {
            self.tell_the_daemon(snapshot.id().to_owned());
        }
        Ok(snapshot)
    }

    /// Asks the daemon to cancel the call of the task `id`, until it follows it or the task ended.
    ///
    /// The request runs on a thread of its own, so that it goes while the session closes.
    fn tell_the_daemon(&self, id: String) {
        let Ok(handle) = Handle::try_current() else {
            return;
        };
        let runtime = self.runtime.clone();
        let transport = self.transport.clone();
        let who = self.who.clone();
        let bounds = self.bounds;
        let spawned = thread::Builder::new()
            .name("precision-cancel".to_owned())
            .spawn(move || {
                let mut pause = FIRST_CANCELLATION_PAUSE;
                while runtime
                    .get(&id)
                    .is_some_and(|task| !task.status().is_final())
                {
                    match handle.block_on(RawCall::cancel_task(&transport, &who, &id, &bounds)) {
                        Ok(_) => return,
                        // The call of the task has not reached the daemon yet.
                        Err(failure) if failure.code() == NOT_FOUND_CODE => {
                            thread::sleep(pause);
                            pause = (pause * 2).min(LONGEST_CANCELLATION_PAUSE);
                        }
                        Err(failure) => {
                            tracing::warn!(%failure, task = %id, "the daemon did not take the cancellation");
                            return;
                        }
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "the cancellation could not be sent to the daemon");
        }
    }

    fn unknown(id: &str) -> McpError {
        McpError::invalid_params(format!("no task is named {id:?}"), None)
    }
}

impl Drop for SessionTasks {
    /// A session that closes asks for the cancellation of its tasks and waits for their work to end.
    /// The process that ends then leaves no change half made.
    fn drop(&mut self) {
        for id in self.runtime.cancel_all() {
            self.tell_the_daemon(id);
        }
        // The work of a task drives its call on the runtime of the session, which keeps running beside this wait.
        if Handle::try_current()
            .is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread)
        {
            tokio::task::block_in_place(|| self.runtime.wait_until_idle());
        }
    }
}
