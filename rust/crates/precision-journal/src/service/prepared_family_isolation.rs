use std::ops::ControlFlow;

use precision_resource_bounds::{
    DetachedMemoryReservation, PendingDiagnosticRetention, ResourceAdmission, ScopedMemory,
};
use precision_wire_model::SourceDiagnosticLease;

use super::isolation_history::IsolationHistory;
use super::journal_instance_id::JournalInstanceId;
use crate::derived::IsolationBuffer;
use crate::{DerivedError, FamilyIsolation, IsolationCause, JournalError};

/// One completed isolation awaiting acceptance of the enclosing Journal, Project or session.
#[derive(Debug)]
pub struct PreparedFamilyIsolation<'workspace> {
    history: IsolationHistory,
    retention: PendingDiagnosticRetention<'workspace>,
    journal: JournalInstanceId,
}

impl<'workspace> PreparedFamilyIsolation<'workspace> {
    pub(super) fn prepare<A>(
        memory: &'workspace ScopedMemory<'_, A>,
        mut history: IsolationHistory,
        journal: JournalInstanceId,
        commit: impl FnOnce() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let retention = authorize_isolation(memory, &mut history, commit)?;
        Ok(retention.map_continue(|retention| Self {
            history,
            retention,
            journal,
        }))
    }

    #[expect(
        clippy::expect_used,
        reason = "preparation commits the report it was given"
    )]
    pub(super) fn latest(&self) -> &FamilyIsolation {
        self.history
            .latest()
            .expect("prepared isolation has a report")
    }

    pub(super) fn belongs_to(&self, journal: JournalInstanceId) -> bool {
        self.journal == journal
    }

    pub(super) fn publish_into(
        self,
        history: &mut IsolationHistory,
    ) -> PendingDiagnosticRetention<'workspace> {
        let Self {
            history: prepared,
            retention,
            ..
        } = self;
        history.append_prepared(prepared);
        retention
    }
}

#[expect(
    clippy::expect_used,
    reason = "a granted retention runs its continuation exactly once"
)]
fn authorize_isolation<'workspace, A>(
    memory: &'workspace ScopedMemory<'_, A>,
    history: &mut IsolationHistory,
    commit: impl FnOnce() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), PendingDiagnosticRetention<'workspace>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let (report, entry_owner) = history
        .prepared_entry_parts()
        .map_err(JournalError::IsolationDiagnosticOwnership)?;
    let (report, lists, report_owner) = report
        .unique_parts()
        .map_err(JournalError::IsolationDiagnosticOwnership)?;
    let mut leases = IsolationBuffer::new(memory);
    let mut owners = IsolationBuffer::new(memory);
    owners.push(entry_owner)?;
    owners.push(report_owner)?;
    for list in lists.iter_mut().flatten() {
        owners.push(list)?;
    }
    collect_cause(&mut report.cause, &mut owners, &mut leases)?;
    for fencing in &mut report.fenced {
        collect_cause(&mut fencing.cause, &mut owners, &mut leases)?;
    }
    for lease in &mut leases.entries {
        let owner = precision_project_format::diagnostic_reservation(lease)
            .map_err(JournalError::IsolationDiagnosticOwnership)?;
        owners.push(owner)?;
    }
    let mut commit = Some(commit);
    let mut committed = None;
    let retention = memory
        .prepare_pending_diagnostic_retention(&mut owners.entries, &mut |permit| {
            let outcome = commit.take().expect("authorized isolation resumes once")();
            if matches!(outcome, Ok(ControlFlow::Continue(()))) {
                permit.seal();
            }
            committed = Some(outcome);
        })
        .map_err(|source| {
            JournalError::IsolationDiagnosticRetention(source.map_admission(Into::into))
        })?;
    match committed.expect("prepared isolation resumed")? {
        ControlFlow::Continue(()) => Ok(ControlFlow::Continue(retention)),
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
    }
}

fn collect_cause<'report, A>(
    cause: &'report mut IsolationCause,
    owners: &mut IsolationBuffer<'_, '_, A, &'report mut DetachedMemoryReservation>,
    leases: &mut IsolationBuffer<'_, '_, A, SourceDiagnosticLease>,
) -> Result<(), JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let (source, owner) = cause
        .unique_parts()
        .map_err(JournalError::IsolationDiagnosticOwnership)?;
    owners.push(owner)?;
    let JournalError::Derived(source) = source else {
        return Ok(());
    };
    let retained = match source {
        DerivedError::RetainedSourceInspection { source, .. }
        | DerivedError::InitialStoredModelInspection { source, .. } => source,
        DerivedError::StoredClaimIdentity(proof)
        | DerivedError::ClaimIdentityRevalidation(proof) => proof.original_mut(),
        DerivedError::StoredClaimShape(proof) | DerivedError::ClaimShapeRevalidation(proof) => {
            proof.original_mut()
        }
        _ => return Ok(()),
    };
    let mut refusal = None;
    let visited = retained.visit_retained_diagnostics(&mut |lease| match leases.reserve_next() {
        Ok(()) => {
            leases.entries.push(lease);
            Ok(ControlFlow::Continue(()))
        }
        Err(source) => {
            refusal = Some(source);
            drop(lease);
            Ok(ControlFlow::Break(()))
        }
    });
    if let Some(source) = refusal {
        return Err(source);
    }
    match visited.map_err(JournalError::IsolationDiagnosticOwnership)? {
        ControlFlow::Continue(owner) => owners.push(owner),
        ControlFlow::Break(()) => Err(JournalError::IsolationDiagnosticUnreported),
    }
}
