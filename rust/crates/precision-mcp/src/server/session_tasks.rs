use std::thread;

use connectrpc::{ConnectError, ErrorCode};
use precision_api::constants::CANCELLED_CALL_MESSAGE;
use precision_api::{
    RawCall, TaskAnswers, TaskOperation, TaskRuntime, TaskSnapshot, TaskTransport,
};
use precision_attribution::AttributionRecord;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use rmcp::ErrorData as McpError;
use rmcp::model::{CallToolResult, CreateTaskResult, GetTaskResult};
use tokio::runtime::{Handle, RuntimeFlavor};

use super::budgeted_call::BudgetedCall;
use super::call_outcome::CallOutcome;
use super::task_view::TaskView;
use crate::catalog::CatalogTool;
use crate::constants::{FIRST_CANCELLATION_PAUSE, LONGEST_CANCELLATION_PAUSE, NOT_FOUND_CODE};

/// The tasks of one session of the server.
///
/// The session runs them, answers about them and ends them with itself.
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

    /// The answer of a task operation: the daemon's, with the tasks of the session as the session holds them.
    pub(super) async fn answer(
        &self,
        operation: TaskOperation,
        call: &BudgetedCall<'_>,
        body: &str,
    ) -> Result<CallToolResult, McpError> {
        let own = TaskAnswers::named_task(body).filter(|id| self.runtime.get(id).is_some());
        let about = |task: &TaskSnapshot| {
            TaskAnswers::about(&Self::shown(task))
                .map(|answer| call.give(body, &answer))
                .map_err(|error| McpError::internal_error(error.to_string(), None))
        };
        match (operation, own) {
            (TaskOperation::Get, Some(id)) => {
                about(&self.runtime.get(&id).ok_or_else(|| Self::unknown(&id))?)
            }
            (TaskOperation::Cancel, Some(id)) => about(&self.cancel(&id)?),
            (TaskOperation::Get | TaskOperation::Cancel, None) => Ok(call
                .answer(body)
                .await
                .unwrap_or_else(CallOutcome::cancelled)),
            (TaskOperation::List, _) => self.list(call, body).await,
        }
    }

    async fn list(&self, call: &BudgetedCall<'_>, body: &str) -> Result<CallToolResult, McpError> {
        let path = call.path();
        let daemon = |asked: String| {
            let path = &path;
            async move {
                RawCall::send_bounded(call.transport, call.who, path, &asked, &self.bounds).await
            }
        };
        let listed = TaskAnswers::listed(&self.runtime, body, &self.bounds, Self::shown, daemon)
            .await
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        Ok(match listed {
            Ok(answer) => call.give(body, &answer),
            Err(failure) => CallOutcome::of(Err(failure), call.entry.marks()),
        })
    }

    /// `task` as the task operations answer it.
    ///
    /// A task of the session keeps the whole result of its tool call, which `tasks/get` gives.
    /// The operations answer its text: the response of the operation or its refusal.
    fn shown(task: &TaskSnapshot) -> TaskSnapshot {
        let text = task.result_json().and_then(|result| {
            let result: CallToolResult = serde_json::from_str(result).ok()?;
            let block = result.content.first()?;
            Some(block.as_text()?.text.clone())
        });
        TaskSnapshot::builder()
            .id(task.id().to_owned())
            .status(task.status())
            .message(task.message().to_owned())
            .created_at(task.created_at())
            .updated_at(task.updated_at())
            .maybe_result_json(text)
            .build()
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
