use super::memory_scope::MemoryScope;
use super::{LiveMemoryReservation, ResourceUsage};

/// Original parent authority and the producer's private local memory account.
#[derive(Debug)]
pub(super) struct ProducerMemoryBinding {
    pub(super) parent: ResourceUsage,
    pub(super) ancestors: Vec<MemoryScope>,
    pub(super) _metadata: LiveMemoryReservation,
}
