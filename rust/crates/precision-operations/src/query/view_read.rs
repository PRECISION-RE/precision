use std::error::Error;
use std::ops::ControlFlow;
use std::sync::Arc;

use precision_journal::{ArbitrationSnapshot, StoredReportRead, StoredReportRequest};
use precision_pass_host::{PassBudget, PassContext, PassFailureKind, PassStop};
use precision_resource_bounds::ResourceBound;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::report_key::ReportKey;
use super::{QueryError, QueryReport, QueryView, ReportLookup, ReportParameters, TimedActivity};
use crate::{LoadedInput, NativeProducerError, OperationError, Operations, StaticAnalysisResult};

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Looks up the stored report of the analysis `parameters` name, running no analysis and writing no store row.
    ///
    /// The decoded report is kept for its parameters, within the `query-reports` and `query-report-memory` bounds.
    /// A kept report answers without a read of the stored bytes while the stamp of its row stays the same,
    /// and without waiting for another query.
    /// Otherwise a lookup waits for another of the same parameters, so that one decode serves both.
    /// One time budget covers the lookup: it is checked before each of its steps and while it waits,
    /// and it cuts short no step.
    /// A nested source stop returns `ControlFlow::Break` without an outcome.
    ///
    /// # Errors
    ///
    /// [`QueryError::TimeBudget`] once the time budget is spent.
    /// Loading, snapshot, host, resource, store or stored payload refusal.
    pub fn stored_report(
        &self,
        parameters: ReportParameters<'_>,
    ) -> Result<ControlFlow<(), ReportLookup>, OperationError> {
        let (_owner, context) = self.retention_scope();
        self.look_up_report(parameters, &context, None)
            .map_err(|error| self.lookup_failure(error))
    }

    /// The lookup of [`Self::stored_report`] after the analysis of `parameters`.
    ///
    /// Only the report returned by the analysis may answer. If another report has taken its place,
    /// the original summary has no current citation. A later query can use the replacement.
    ///
    /// # Errors
    ///
    /// Those of [`Self::stored_report`].
    pub fn stored_report_of(
        &self,
        parameters: ReportParameters<'_>,
        analysis: StaticAnalysisResult,
    ) -> Result<ControlFlow<(), ReportLookup>, OperationError> {
        // Do not publish an in-memory result under the requested parameters until its key,
        // journal and current stamp have been checked.
        if let crate::StaticCacheOutcome::Uncached { provider, cause } = *analysis.cache() {
            return Ok(ControlFlow::Continue(ReportLookup::Unattested(
                precision_journal::ProviderAttestationError { provider, cause },
            )));
        }
        let Some(stored) = analysis.into_stored() else {
            return Ok(ControlFlow::Continue(ReportLookup::Missing));
        };
        let (_owner, context) = self.retention_scope();
        let held = Arc::new(QueryReport::new(stored));
        self.look_up_report(parameters, &context, Some(held))
            .map_err(|error| self.lookup_failure(error))
    }

    /// The refusal of a lookup, which names the time budget when a spent one caused it.
    fn lookup_failure(&self, error: OperationError) -> OperationError {
        if !is_time_stop(&error) {
            return error;
        }
        tracing::debug!(%error, "the time budget of a query is spent before its report is found");
        self.query_stop(PassStop::DeadlineReached)
    }

    /// The lookup of [`Self::stored_report`], whose time `context` measures.
    fn look_up_report(
        &self,
        parameters: ReportParameters<'_>,
        context: &PassContext,
        supplied: Option<Arc<QueryReport>>,
    ) -> Result<ControlFlow<(), ReportLookup>, OperationError> {
        if crate::execution::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let in_time = || {
            PassBudget::new(context)
                .checkpoint()
                .map_err(|stop| self.query_stop(stop))
        };
        let ControlFlow::Continue(loaded) = self.image(parameters.input)? else {
            return Ok(ControlFlow::Break(()));
        };
        let hosted = loaded
            .hosted()
            .ok_or(NativeProducerError::UnacceptedInput)?;
        in_time()?;
        let ControlFlow::Continue(snapshot) = self.project().journal().arbitration_snapshot()?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let key = ReportKey::from(parameters);
        let slot = self.report_slots().slot(&key);
        let in_memory = || self.reports().get(&key).or_else(|| slot.latest());
        let checking_supplied = supplied.is_some();
        let mut held = supplied.or_else(in_memory);
        // The turn to read the stored report is taken only when no report in memory answers.
        let mut turn = None;
        loop {
            if held.is_none() && turn.is_none() {
                turn = Some(slot.read_turn(|| self.wait_in_time(context))?);
                held = in_memory();
            }
            in_time()?;
            let request = StoredReportRequest::builder()
                .loaded(hosted)
                .snapshot(&snapshot)
                .providers(self.native_providers())
                .additional_entries(parameters.additional_entries)
                .minimum_string_characters(parameters.minimum_string_characters)
                .maybe_held(held.as_deref().map(|report| &report.stored().identity))
                .held_only(turn.is_none())
                .build();
            let ControlFlow::Continue(read) = self
                .project()
                .journal()
                .read_stored_report(self.host(), context, self.bounds(), request)
                .map_err(Self::native_run_failure)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let report = match (read, held.take()) {
                (StoredReportRead::NotHeld, _) => {
                    if checking_supplied {
                        return Ok(ControlFlow::Continue(ReportLookup::Missing));
                    }
                    continue;
                }
                (StoredReportRead::Read(report), _) => {
                    tracing::debug!(input = %parameters.input, "a stored report is decoded");
                    Arc::new(QueryReport::new(*report))
                }
                (StoredReportRead::Rewritten(identity), Some(report)) => {
                    Arc::new(report.rewritten(*identity))
                }
                (StoredReportRead::Held, Some(report)) if !checking_supplied => {
                    return Ok(self.found(report, &loaded, snapshot));
                }
                (StoredReportRead::Held, Some(report)) => report,
                (StoredReportRead::Missing, _) => {
                    self.reports().remove(&key);
                    return Ok(ControlFlow::Continue(ReportLookup::Missing));
                }
                (StoredReportRead::Unattested(refused), _) => {
                    self.reports().remove(&key);
                    return Ok(ControlFlow::Continue(ReportLookup::Unattested(refused)));
                }
                (StoredReportRead::Held | StoredReportRead::Rewritten(_), None) => {
                    return Err(QueryError::HeldWithoutReport.into());
                }
            };
            slot.set_latest(&report);
            self.keep_report(key, &report);
            return Ok(self.found(report, &loaded, snapshot));
        }
    }

    /// The view a query answers from, once its report is found.
    fn found(
        &self,
        report: Arc<QueryReport>,
        loaded: &Arc<LoadedInput>,
        snapshot: ArbitrationSnapshot,
    ) -> ControlFlow<(), ReportLookup> {
        ControlFlow::Continue(ReportLookup::Found(
            QueryView::builder()
                .report(report)
                .input(Arc::clone(loaded))
                .snapshot(Arc::new(snapshot))
                .decoder(self.primary_decoder_handle())
                .build(),
        ))
    }

    /// Refuses a wait for another query once the time budget of `context` is spent.
    fn wait_in_time(&self, context: &PassContext) -> Result<(), OperationError> {
        PassBudget::new(context)
            .checkpoint()
            .map_err(|stop| match stop {
                PassStop::DeadlineReached => QueryError::TimeBudget {
                    activity: TimedActivity::ReadWait,
                    bound: ResourceBound::PassTimeBudget,
                    limit: self.bounds().limit(ResourceBound::PassTimeBudget),
                }
                .into(),
                stop => self.query_stop(stop),
            })
    }

    /// Keeps `report` for the next queries of its parameters, accounting for its memory.
    fn keep_report(&self, key: ReportKey, report: &Arc<QueryReport>) {
        let bytes = report
            .stored()
            .retained_bytes
            .saturating_add(report.index().retained_bytes());
        if !self
            .reports()
            .keep(key, Arc::clone(report), bytes, self.bounds())
        {
            tracing::warn!(
                bytes,
                "a decoded report is not kept: it exceeds the query report bounds"
            );
        }
    }

    /// The view a query answers from: the stored report of `parameters` and the analysis view it was found under.
    ///
    /// A nested source stop returns `ControlFlow::Break` without a view.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::stored_report`] and [`QueryError`] when no report answers.
    pub fn query_view(
        &self,
        parameters: ReportParameters<'_>,
    ) -> Result<ControlFlow<(), QueryView>, OperationError> {
        let ControlFlow::Continue(lookup) = self.stored_report(parameters)? else {
            return Ok(ControlFlow::Break(()));
        };
        match lookup {
            ReportLookup::Found(view) => Ok(ControlFlow::Continue(view)),
            ReportLookup::Missing => Err(QueryError::ReportMissing {
                input: parameters.input,
                bound: ResourceBound::DerivedCacheSize,
                limit: self.bounds().limit(ResourceBound::DerivedCacheSize),
            }
            .into()),
            ReportLookup::Unattested(refused) => Err(QueryError::ReportUnavailable(refused).into()),
        }
    }
}

/// Whether `error` or one of its causes is a spent time budget.
fn is_time_stop(error: &(dyn Error + 'static)) -> bool {
    std::iter::successors(Some(error), |cause| (*cause).source()).any(|cause| {
        matches!(
            cause.downcast_ref::<PassStop>(),
            Some(PassStop::DeadlineReached)
        ) || matches!(
            cause.downcast_ref::<PassFailureKind>(),
            Some(
                PassFailureKind::BudgetExceeded { .. }
                    | PassFailureKind::Stopped(PassStop::DeadlineReached)
            )
        )
    })
}

#[cfg(test)]
mod tests;
