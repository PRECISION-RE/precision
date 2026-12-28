use std::ops::{Deref, DerefMut};
use std::sync::MutexGuard;

use super::usage_state::UsageState;

/// Root gate and its local counter held in the required order.
pub(super) struct UsageGuard<'a> {
    // The counter unlocks before the transaction gate.
    pub(super) state: MutexGuard<'a, UsageState>,
    pub(super) _gate: MutexGuard<'a, ()>,
}

impl Deref for UsageGuard<'_> {
    type Target = UsageState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for UsageGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}
