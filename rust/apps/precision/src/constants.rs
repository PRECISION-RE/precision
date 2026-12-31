//! Names, times and sizes of the binary.

use std::time::Duration;

/// Characters a line of standard error keeps from its start when it is longer than it may be.
pub(crate) const MESSAGE_HEAD_CHARACTERS: usize = 3072;

/// Characters such a line keeps from its end, where a sentence says what became of what it names.
pub(crate) const MESSAGE_TAIL_CHARACTERS: usize = 1024;

/// Refused files of a project that one opening names, before it only counts them.
pub(crate) const REFUSALS_NAMED: usize = 32;

/// Name of the binary, as the startup line states it.
pub(crate) const BINARY_NAME: &str = "precision";

/// Options included in the configuration-source report.
pub(crate) const REPORTED_OPTIONS: [&str; 6] = [
    "project",
    "mode",
    "client",
    "author",
    "tracking_level",
    "safe_mode",
];

/// Version of the binary, as the startup line states it.
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Directory, in the configuration directory of the user, that holds the configuration file of the binary.
pub(crate) const CONFIGURATION_DIRECTORY: &str = "precision";

/// Name of the configuration file of the user.
pub(crate) const CONFIGURATION_FILE_NAME: &str = "precision.toml";

/// Key of the configuration file, and name shown in the startup line, of the log level.
pub(crate) const LOG_LEVEL_KEY: &str = "log-level";

/// Name of the option that sets the log level, as the parser of the command line knows it.
pub(crate) const LOG_LEVEL_ARGUMENT: &str = "log_level";

/// Name of the command that initialises a project.
pub(crate) const INIT_COMMAND: &str = "init";

/// Name of the local command for removing one rejected report.
pub(crate) const DISCARD_REPORT_COMMAND: &str = "discard-report";

/// Name of the local command for reviewing a pending change before opening a project.
pub(crate) const RECOVER_FILES_COMMAND: &str = "recover-files";

/// Name of the command that runs the daemon.
pub(crate) const DAEMON_COMMAND: &str = "daemon";

/// Name of the command git runs to merge a file of the project tree.
pub(crate) const MERGE_DRIVER_COMMAND: &str = "merge-driver";

/// Merge argument holding the common ancestor.
pub(crate) const MERGE_BASE_ARGUMENT: &str = "base";

/// Merge argument holding the output version.
pub(crate) const MERGE_OURS_ARGUMENT: &str = "ours";

/// Merge argument holding their version.
pub(crate) const MERGE_THEIRS_ARGUMENT: &str = "theirs";

/// Merge argument holding the project file path.
pub(crate) const MERGE_PATH_ARGUMENT: &str = "path";

/// Name of the command that serves the operations over MCP.
#[cfg(feature = "mcp")]
pub(crate) const MCP_COMMAND: &str = "mcp";

/// Name of the client that makes the calls of the MCP server unless the command line names another.
#[cfg(feature = "mcp")]
pub(crate) const MCP_CLIENT_NAME: &str = "mcp";

/// Time between two looks of the daemon at whether a checkpoint is due.
pub(crate) const CHECKPOINT_CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// Exit code of a command that failed.
pub(crate) const EXIT_FAILURE_CODE: u8 = 1;

/// Exit code of a merge that left a conflict; git reads a driver exit of 1 to 128 as a conflict.
pub(crate) const MERGE_CONFLICT_CODE: u8 = 1;

/// Highest exit code git reads as a merge outcome; a driver exiting above it has failed.
pub(crate) const GIT_MERGE_OUTCOME_CODE_LIMIT: u8 = 128;

/// Exit code of a merge driver that refused its input or failed, which git reads as a failed merge.
pub(crate) const MERGE_DRIVER_FAILURE_CODE: u8 = GIT_MERGE_OUTCOME_CODE_LIMIT + 1;
