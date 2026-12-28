use std::error::Error;

/// Refusal to retain memory ownership beyond its workspace facade.
#[derive(Debug, thiserror::Error)]
pub enum MemoryDetachError<Admission: Error + 'static> {
    /// Original admission refusal.
    #[error("memory ownership admission failed")]
    Admission(#[source] Admission),
    /// The shared counter layout exceeds the account representation.
    #[error("shared memory counter layout cannot be represented")]
    Layout,
    /// The shared counter allocation failed.
    #[error("shared memory counter allocation failed")]
    Allocation(#[source] triomphe::AllocError),
}

impl<Admission: Error + 'static> MemoryDetachError<Admission> {
    /// Changes the original admission carrier and preserves all detachment failure categories.
    pub fn map_admission<Mapped: Error + 'static>(
        self,
        map: impl FnOnce(Admission) -> Mapped,
    ) -> MemoryDetachError<Mapped> {
        match self {
            Self::Admission(source) => MemoryDetachError::Admission(map(source)),
            Self::Layout => MemoryDetachError::Layout,
            Self::Allocation(source) => MemoryDetachError::Allocation(source),
        }
    }
}
