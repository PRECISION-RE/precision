use std::ops::Deref;

use precision_resource_bounds::{DetachedMemoryReservation, ResourceAdmission, ScopedMemory};
use triomphe::{Arc, UniqueArc};

use super::advance::PreparedGenerationAdvance;
use super::{FamilyFault, GenerationAdvance, IsolationCause, NamespaceFencing};
use crate::JournalError;
use crate::derived::{DerivedError, IsolationItems, shared_allocation_size};

/// One accepted catalogue isolation, with the original report kept under the shared owner.
#[derive(Debug, Clone)]
pub struct FamilyIsolation(Arc<IsolationReportBacking>);

/// The evidence and effect of one catalogue isolation.
#[derive(Debug)]
pub struct IsolationReport {
    /// The refusal the catalogue read raised before isolation, with its source chain intact.
    pub cause: IsolationCause,
    /// The structural faults that sealed their families, in generation order.
    pub faults: Vec<FamilyFault>,
    /// The namespaces fenced in families that remained active, with their original refusals.
    pub fenced: Vec<NamespaceFencing>,
    /// The generations changed and the namespaces whose baselines were lost.
    pub advance: GenerationAdvance,
}

#[derive(Debug)]
struct IsolationReportBacking {
    report: IsolationReport,
    list_custody: [Option<DetachedMemoryReservation>; ISOLATION_LIST_COUNT],
    custody: DetachedMemoryReservation,
}

const ISOLATION_LIST_COUNT: usize = 4;

impl FamilyIsolation {
    pub(crate) fn prepare<A>(
        memory: &ScopedMemory<'_, A>,
        cause: IsolationCause,
        faults: IsolationItems<FamilyFault>,
        fenced: IsolationItems<NamespaceFencing>,
        advance: PreparedGenerationAdvance,
    ) -> Result<Self, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let bytes = shared_allocation_size::<IsolationReportBacking>()
            .ok_or(JournalError::IsolationHistoryLayout)?;
        let mut reservation = memory.reserve(bytes).map_err(Into::<DerivedError>::into)?;
        let custody = reservation.detach().map_err(|source| {
            JournalError::IsolationHistoryDetach(source.map_admission(Into::into))
        })?;
        let report = UniqueArc::try_new(IsolationReportBacking {
            report: IsolationReport {
                cause,
                faults: faults.entries,
                fenced: fenced.entries,
                advance: advance.advance,
            },
            list_custody: [
                faults.custody,
                fenced.custody,
                advance.sealed,
                advance.withdrawn,
            ],
            custody,
        })
        .map_err(JournalError::IsolationHistoryAllocation)?;
        Ok(Self(report.shareable()))
    }

    pub(crate) fn unique_parts(
        &mut self,
    ) -> Result<
        (
            &mut IsolationReport,
            &mut [Option<DetachedMemoryReservation>],
            &mut DetachedMemoryReservation,
        ),
        precision_wire_model::SourceDiagnosticFinalizationError,
    > {
        let backing = Arc::get_mut(&mut self.0)
            .ok_or(precision_wire_model::SourceDiagnosticFinalizationError::SharedOwner)?;
        Ok((
            &mut backing.report,
            &mut backing.list_custody,
            &mut backing.custody,
        ))
    }
}

impl Deref for FamilyIsolation {
    type Target = IsolationReport;

    fn deref(&self) -> &Self::Target {
        &self.0.report
    }
}
