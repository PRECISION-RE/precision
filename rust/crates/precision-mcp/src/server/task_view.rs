use std::time::Duration;

use precision_api::constants::TASK_POLL_INTERVAL;
use precision_api::{TaskSnapshot, TaskStatus, TaskTimeError};
use rmcp::model::{DetailedTask, JsonObject, Task, TaskPayload, TaskStatus as McpTaskStatus};
use serde_json::{Value, json};

use crate::constants::TASK_INTERNAL_ERROR_CODE;

/// A task of the runtime as the MCP tasks extension shows it.
#[derive(Debug, Clone, Copy)]
pub struct TaskView;

impl TaskView {
    /// The task as it stands, without its payload, to hand to the client when the call is accepted.
    ///
    /// # Errors
    ///
    /// [`TaskTimeError`] when a time of the task cannot be written as text.
    pub fn seed(snapshot: &TaskSnapshot) -> Result<Task, TaskTimeError> {
        let status = match snapshot.status() {
            TaskStatus::Working | TaskStatus::InputRequired => McpTaskStatus::Working,
            TaskStatus::Completed => McpTaskStatus::Completed,
            TaskStatus::Failed => McpTaskStatus::Failed,
            TaskStatus::Cancelled => McpTaskStatus::Cancelled,
        };
        Ok(Task::new(
            snapshot.id(),
            status,
            snapshot.created_at_text()?,
            snapshot.updated_at_text()?,
        )
        .with_status_message(snapshot.message())
        .with_poll_interval_ms(Self::poll_interval_ms()))
    }

    /// The task with the payload of its status: the result once completed, the error once failed.
    ///
    /// The runtime never asks a client for input, so a task is never shown as waiting for it.
    ///
    /// # Errors
    ///
    /// [`TaskTimeError`] when a time of the task cannot be written as text.
    pub fn detailed(snapshot: &TaskSnapshot) -> Result<DetailedTask, TaskTimeError> {
        let payload = match snapshot.status() {
            TaskStatus::Working | TaskStatus::InputRequired => TaskPayload::Working,
            TaskStatus::Cancelled => TaskPayload::Cancelled,
            TaskStatus::Failed => TaskPayload::Failed {
                error: Self::error(snapshot.message()),
            },
            TaskStatus::Completed => match Self::result(snapshot) {
                Some(result) => TaskPayload::Completed { result },
                None => TaskPayload::Failed {
                    error: Self::error("the task completed without a readable result"),
                },
            },
        };
        Ok(DetailedTask::new(Self::seed(snapshot)?, payload))
    }

    fn result(snapshot: &TaskSnapshot) -> Option<JsonObject> {
        match serde_json::from_str::<Value>(snapshot.result_json()?).ok()? {
            Value::Object(object) => Some(object),
            _ => None,
        }
    }

    fn error(message: &str) -> JsonObject {
        match json!({ "code": TASK_INTERNAL_ERROR_CODE, "message": message }) {
            Value::Object(object) => object,
            _ => JsonObject::new(),
        }
    }

    fn poll_interval_ms() -> u64 {
        u64::try_from(Duration::as_millis(&TASK_POLL_INTERVAL)).unwrap_or(u64::MAX)
    }
}
