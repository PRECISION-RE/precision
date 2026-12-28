use precision_contract::precision::operation::v1 as wire;

use crate::constants::{TASK_POLL_INTERVAL, TASK_TIME_TO_LIVE};
use crate::tasks::{TaskSnapshot, TaskStatus, TaskTimeError};

/// The mapping of a task of the runtime to the message of the operation package.
///
/// No arm of a match here is a wildcard: a status added to the runtime does not compile until it is mapped.
#[derive(Debug, Clone, Copy)]
pub struct TaskMapping;

impl TaskMapping {
    /// The task as the client follows it.
    ///
    /// # Errors
    ///
    /// [`TaskTimeError`] when a time of the task cannot be written as text.
    pub fn task(task: &TaskSnapshot) -> Result<wire::Task, TaskTimeError> {
        Ok(wire::Task {
            task_id: task.id().to_owned(),
            status: Self::status(task.status()).into(),
            status_message: task.message().to_owned(),
            created_at: task.created_at_text()?,
            last_updated_at: task.updated_at_text()?,
            ttl_ms: u32::try_from(TASK_TIME_TO_LIVE.as_millis()).ok(),
            poll_interval_ms: u32::try_from(TASK_POLL_INTERVAL.as_millis()).ok(),
            result_json: task.result_json().map(str::to_owned),
            ..wire::Task::default()
        })
    }

    const fn status(status: TaskStatus) -> wire::TaskStatus {
        match status {
            TaskStatus::Working => wire::TaskStatus::TASK_STATUS_WORKING,
            TaskStatus::InputRequired => wire::TaskStatus::TASK_STATUS_INPUT_REQUIRED,
            TaskStatus::Completed => wire::TaskStatus::TASK_STATUS_COMPLETED,
            TaskStatus::Failed => wire::TaskStatus::TASK_STATUS_FAILED,
            TaskStatus::Cancelled => wire::TaskStatus::TASK_STATUS_CANCELLED,
        }
    }
}
