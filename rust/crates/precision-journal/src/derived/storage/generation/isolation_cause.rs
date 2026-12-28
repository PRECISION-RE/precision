use std::ops::Deref;

use precision_resource_bounds::{DetachedMemoryReservation, ResourceAdmission, ScopedMemory};
use triomphe::{Arc, UniqueArc};

use crate::{DerivedError, JournalError};

/// Shared original failure explaining an accepted isolation.
#[derive(Debug, Clone)]
pub struct IsolationCause(Arc<IsolationCauseBacking>);

#[derive(Debug)]
struct IsolationCauseBacking {
    source: JournalError,
    custody: DetachedMemoryReservation,
}

impl IsolationCause {
    pub(crate) fn prepare<A>(
        memory: &ScopedMemory<'_, A>,
        source: JournalError,
    ) -> Result<Self, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let bytes = crate::derived::shared_allocation_size::<IsolationCauseBacking>()
            .ok_or(JournalError::IsolationCauseLayout)?;
        let mut reservation = memory.reserve(bytes).map_err(Into::<DerivedError>::into)?;
        let custody = reservation.detach().map_err(|source| {
            JournalError::IsolationCauseDetach(source.map_admission(Into::into))
        })?;
        let cause = UniqueArc::try_new(IsolationCauseBacking { source, custody })
            .map_err(JournalError::IsolationCauseAllocation)?;
        Ok(Self(cause.shareable()))
    }

    pub(crate) fn unique_parts(
        &mut self,
    ) -> Result<
        (&mut JournalError, &mut DetachedMemoryReservation),
        precision_wire_model::SourceDiagnosticFinalizationError,
    > {
        let backing = Arc::get_mut(&mut self.0)
            .ok_or(precision_wire_model::SourceDiagnosticFinalizationError::SharedOwner)?;
        Ok((&mut backing.source, &mut backing.custody))
    }
}

impl Deref for IsolationCause {
    type Target = JournalError;

    fn deref(&self) -> &Self::Target {
        &self.0.source
    }
}

impl AsRef<JournalError> for IsolationCause {
    fn as_ref(&self) -> &JournalError {
        self
    }
}
