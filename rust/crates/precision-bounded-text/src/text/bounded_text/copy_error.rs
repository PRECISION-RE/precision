/// A stopped or unallocatable checked copy of validated text.
#[derive(Debug, thiserror::Error)]
pub enum BoundedTextCopyError<E: std::error::Error + 'static> {
    /// The original cooperative checkpoint refused traversal.
    #[error("text copy was stopped")]
    Stopped(#[source] E),
    /// The allocator refused the requested text backing.
    #[error("text copy could not allocate its backing")]
    Allocation(#[source] std::collections::TryReserveError),
}
