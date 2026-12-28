/// Where a long operation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    /// The operation is running.
    Working,
    /// The operation waits for an answer of its client.
    InputRequired,
    /// The operation ended and its result can be read.
    Completed,
    /// The operation ended with an error.
    Failed,
    /// The client cancelled the operation.
    Cancelled,
}

impl TaskStatus {
    /// Whether the operation ended, so that its status no longer changes.
    #[must_use]
    pub const fn is_final(self) -> bool {
        match self {
            Self::Working | Self::InputRequired => false,
            Self::Completed | Self::Failed | Self::Cancelled => true,
        }
    }
}
