use std::error::Error;

use precision_resource_bounds::MemoryDetachError;

/// Failure to prepare a retained stored-row cause before model work.
#[derive(Debug, thiserror::Error)]
pub enum StoredRowCausePreparationError<Admission: Error + 'static> {
    /// The original account refused backing residency.
    #[error("stored-row cause admission failed")]
    Admission(#[source] Admission),
    /// A backing allocation has no representable layout.
    #[error("stored-row cause layout cannot be represented")]
    Layout,
    /// A backing allocation failed.
    #[error("stored-row cause allocation failed")]
    Allocation(#[source] triomphe::AllocError),
    /// The original workspace could not transfer its custody.
    #[error("stored-row cause custody transfer failed")]
    Detach(#[source] MemoryDetachError<Admission>),
}

impl<Admission: Error + Into<super::DerivedError> + 'static>
    From<StoredRowCausePreparationError<Admission>> for super::DerivedError
{
    fn from(source: StoredRowCausePreparationError<Admission>) -> Self {
        match source {
            StoredRowCausePreparationError::Admission(source)
            | StoredRowCausePreparationError::Detach(MemoryDetachError::Admission(source)) => {
                source.into()
            }
            StoredRowCausePreparationError::Layout
            | StoredRowCausePreparationError::Detach(MemoryDetachError::Layout) => {
                Self::StoredCauseLayout
            }
            StoredRowCausePreparationError::Allocation(source)
            | StoredRowCausePreparationError::Detach(MemoryDetachError::Allocation(source)) => {
                Self::StoredCauseAllocation(source)
            }
        }
    }
}
