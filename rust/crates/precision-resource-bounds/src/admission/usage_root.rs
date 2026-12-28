use std::sync::Mutex;

use super::usage_state::UsageState;

/// One independent account root and its short transaction gate.
#[derive(Default)]
pub(super) struct UsageRoot {
    pub(super) gate: Mutex<()>,
    pub(super) state: Mutex<UsageState>,
}
