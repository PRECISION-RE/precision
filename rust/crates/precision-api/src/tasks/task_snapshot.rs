use std::time::SystemTime;

use bon::Builder;

use super::error::TaskTimeError;
use super::task_status::TaskStatus;
use super::time::rfc3339;

/// A task as it stands at one moment.
///
/// Built with [`TaskSnapshot::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct TaskSnapshot {
    id: String,
    status: TaskStatus,
    message: String,
    created_at: SystemTime,
    updated_at: SystemTime,
    result_json: Option<String>,
}

impl TaskSnapshot {
    /// Identifier of the task, given by the runtime.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Where the task stands.
    #[must_use]
    pub const fn status(&self) -> TaskStatus {
        self.status
    }

    /// A line that says what the task is doing or why it ended.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// When the task was created.
    #[must_use]
    pub const fn created_at(&self) -> SystemTime {
        self.created_at
    }

    /// When the task last changed.
    #[must_use]
    pub const fn updated_at(&self) -> SystemTime {
        self.updated_at
    }

    /// When the task was created, as an RFC 3339 text in UTC.
    ///
    /// # Errors
    ///
    /// [`TaskTimeError`] for an instant before the Unix epoch or beyond the calendar.
    pub fn created_at_text(&self) -> Result<String, TaskTimeError> {
        rfc3339(self.created_at)
    }

    /// When the task last changed, as an RFC 3339 text in UTC.
    ///
    /// # Errors
    ///
    /// [`TaskTimeError`] for an instant before the Unix epoch or beyond the calendar.
    pub fn updated_at_text(&self) -> Result<String, TaskTimeError> {
        rfc3339(self.updated_at)
    }

    /// The response of the operation as `ProtoJSON` text, present once the task completed.
    #[must_use]
    pub fn result_json(&self) -> Option<&str> {
        self.result_json.as_deref()
    }
}
