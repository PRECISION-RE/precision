//! Constants of the cargo runner.

/// Variable cargo sets for the processes it launches, holding the path of its own executable.
pub(super) const CARGO_PATH_VARIABLE: &str = "CARGO";

/// Program looked up on the search path when cargo did not launch the task runner.
pub(super) const DEFAULT_CARGO_PROGRAM: &str = "cargo";
