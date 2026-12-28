use super::ResourceRun;

/// One inherited account and the facade that governs it.
#[derive(Debug, Clone)]
pub(super) struct MemoryScope {
    pub(super) account: Option<ResourceRun>,
    pub(super) facade: ResourceRun,
}
