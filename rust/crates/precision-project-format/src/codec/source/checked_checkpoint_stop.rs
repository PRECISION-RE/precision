/// Internal interruption of a checked token scan.
#[derive(Debug, thiserror::Error)]
#[error("checked source traversal interrupted")]
pub(super) struct CheckedCheckpointStop;
