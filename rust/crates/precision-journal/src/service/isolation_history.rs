use std::fmt;

use precision_resource_bounds::{DetachedMemoryReservation, ResourceAdmission, ScopedMemory};
use triomphe::UniqueArc;

use crate::{DerivedError, FamilyIsolation, JournalError};

/// Published order of original isolation reports.
#[derive(Default)]
pub(super) struct IsolationHistory {
    head: Option<UniqueArc<IsolationHistoryEntry>>,
}

struct IsolationHistoryEntry {
    report: FamilyIsolation,
    previous: Option<UniqueArc<IsolationHistoryEntry>>,
    custody: DetachedMemoryReservation,
}

impl fmt::Debug for IsolationHistory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IsolationHistory")
            .field("latest", &self.latest())
            .finish_non_exhaustive()
    }
}

impl IsolationHistory {
    pub(super) fn reports(&self) -> Vec<FamilyIsolation> {
        let mut reports = Vec::new();
        let mut next = self.head.as_deref();
        while let Some(entry) = next {
            reports.push(entry.report.clone());
            next = entry.previous.as_deref();
        }
        reports.reverse();
        reports
    }

    pub(super) fn prepare_next<A>(
        memory: &ScopedMemory<'_, A>,
        report: FamilyIsolation,
    ) -> Result<Self, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let bytes = crate::derived::shared_allocation_size::<IsolationHistoryEntry>()
            .ok_or(JournalError::IsolationHistoryLayout)?;
        let mut reservation = memory.reserve(bytes).map_err(Into::<DerivedError>::into)?;
        let custody = reservation.detach().map_err(|source| {
            JournalError::IsolationHistoryDetach(source.map_admission(Into::into))
        })?;
        let entry = UniqueArc::try_new(IsolationHistoryEntry {
            report,
            previous: None,
            custody,
        })
        .map_err(JournalError::IsolationHistoryAllocation)?;
        Ok(Self { head: Some(entry) })
    }

    pub(super) fn append_prepared(&mut self, mut pending: Self) {
        let mut tail = &mut pending.head;
        while let Some(entry) = tail {
            tail = &mut entry.previous;
        }
        *tail = self.head.take();
        self.head = pending.head.take();
    }

    pub(super) fn latest(&self) -> Option<&FamilyIsolation> {
        self.head.as_deref().map(|entry| &entry.report)
    }

    pub(super) fn prepared_entry_parts(
        &mut self,
    ) -> Result<
        (&mut FamilyIsolation, &mut DetachedMemoryReservation),
        precision_wire_model::SourceDiagnosticFinalizationError,
    > {
        let entry = self
            .head
            .as_deref_mut()
            .ok_or(precision_wire_model::SourceDiagnosticFinalizationError::SharedOwner)?;
        Ok((&mut entry.report, &mut entry.custody))
    }
}

impl Drop for IsolationHistory {
    fn drop(&mut self) {
        let mut head = self.head.take();
        while let Some(entry) = head {
            let mut entry = entry;
            head = entry.previous.take();
            drop(entry);
        }
    }
}
