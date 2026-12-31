use std::ops::ControlFlow;

use precision_version_control::GitOperation;

use crate::arguments::OutputFormat;
use crate::error::ApplicationError;

/// A session that could not finish checkpointing all entries.
/// The command may already have returned its answer on stdout.
#[derive(Debug, Copy, Clone)]
pub(crate) enum CheckpointNotice {
    /// The checkpoint or its worker failed. A previous run may already have committed.
    Failed,
    /// A recorded entry is not in the tree, so no checkpoint was made.
    Pending,
    /// The pending entries wait for Git.
    Postponed(GitOperation),
}

impl CheckpointNotice {
    /// Report separately from the answer, without copying call arguments or error text into JSON.
    pub(crate) fn report(
        self,
        format: OutputFormat,
        result: &Result<ControlFlow<()>, ApplicationError>,
    ) {
        let command = match result {
            Ok(ControlFlow::Continue(())) => "completed",
            Ok(ControlFlow::Break(())) => "stopped",
            Err(_) => "failed",
        };
        let message = match format {
            OutputFormat::Json => match self {
                Self::Failed | Self::Pending => serde_json::json!({
                    "event": "sessionCheckpoint", "command": command, "checkpoint": "failed"
                }),
                Self::Postponed(operation) => serde_json::json!({
                    "event": "sessionCheckpoint", "command": command, "checkpoint": "postponed",
                    "postponedBy": operation.to_string(),
                }),
            }
            .to_string(),
            OutputFormat::Text | OutputFormat::Hexadecimal => match self {
                Self::Failed => {
                    format!("the command {command}. Check `precision status` before retrying it")
                }
                Self::Pending => format!(
                    "the command {command}. A recorded entry is not yet written to the tree, so no checkpoint was made"
                ),
                Self::Postponed(operation) => format!(
                    "the command {command}. Git postponed the checkpoint ({operation}). Entries wait in the journal"
                ),
            },
        };
        super::notice(&message);
    }
}
