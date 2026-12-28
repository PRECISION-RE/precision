/// Input-size bound below the small image fixture's byte length.
pub(crate) const INPUT_REFUSAL_BOUND_BYTES: &str = "100";

/// File-size bound above the image and project-file fixtures' byte lengths.
pub(crate) const ADMITTING_SIZE_BOUND_BYTES: &str = "100000000";

/// Native Windows fast-fail status used by Rust's fatal application abort.
#[cfg(all(feature = "fault-injection", windows))]
pub(crate) const WINDOWS_ABORT_EXIT_STATUS: i32 = -1_073_740_791;

/// SIGABRT on the supported Linux GNU test host.
#[cfg(all(feature = "fault-injection", unix))]
pub(crate) const UNIX_ABORT_SIGNAL: i32 = 6;
