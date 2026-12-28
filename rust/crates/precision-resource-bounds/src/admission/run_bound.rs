use std::sync::atomic::AtomicBool;

use super::{BoundRole, ResourceLimit};

/// One declared bound and its consumption state.
#[derive(Debug, bon::Builder)]
pub(super) struct RunBound {
    pub(super) role: BoundRole,
    pub(super) limit: ResourceLimit,
    #[builder(default)]
    pub(super) consumed: AtomicBool,
}
