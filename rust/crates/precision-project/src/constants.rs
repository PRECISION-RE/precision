//! Constants of the project coordinator: the local state, the checkpoint timing and the named cut points.

use std::time::Duration;

pub use precision_project_format::constants::LOCAL_STATE_DIRECTORY;

/// Name of the store file in [`LOCAL_STATE_DIRECTORY`].
pub const STORE_FILE_NAME: &str = "state.redb";

/// Time without change after which the entries not yet checkpointed are checkpointed.
pub const DEFAULT_IDLE_INTERVAL: Duration = Duration::from_secs(30);

/// Client and author recorded for the changes imported from outside the project.
pub const EXTERNAL_CLIENT: &str = "vcs-external";

/// Client and author of qualified canonical forward migrations.
pub const FORMAT_MIGRATION_CLIENT: &str = "format-migration";

/// Cut point: the intent of a checkpoint is durable and no object of the commit is written.
#[cfg(feature = "fault-injection")]
pub const CHECKPOINT_INTENT_RECORDED: precision_cut_points::CutPoint =
    precision_cut_points::CutPoint::new("checkpoint-intent-recorded");

/// Cut point: the branch, its log and the index are flushed and the checkpoint is not recorded yet.
#[cfg(feature = "fault-injection")]
pub const CHECKPOINT_FLUSHED_BEFORE_RECORD: precision_cut_points::CutPoint =
    precision_cut_points::CutPoint::new("checkpoint-flushed-before-record");

/// Entry that makes a directory the working tree of a repository.
pub(crate) const REPOSITORY_ENTRY: &str = ".git";
