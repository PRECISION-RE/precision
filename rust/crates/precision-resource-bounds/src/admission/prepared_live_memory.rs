use super::{ResourceRun, producer_memory_binding::ProducerMemoryBinding, usage_root::UsageRoot};

/// Exclusive authorization for one already-admitted live registration.
pub(super) struct PreparedLiveMemory<'a> {
    pub(super) root: &'a UsageRoot,
    pub(super) producer: Option<&'a ResourceRun>,
    pub(super) binding: Option<&'a ProducerMemoryBinding>,
    pub(super) bytes: &'a mut u64,
    pub(super) sealed: &'a mut bool,
}

impl PreparedLiveMemory<'_> {
    pub(super) fn seal(self) {
        super::memory_transaction::seal_prepared(
            self.root,
            self.producer,
            self.binding,
            *self.bytes,
        );
        *self.bytes = 0;
        *self.sealed = true;
    }
}
