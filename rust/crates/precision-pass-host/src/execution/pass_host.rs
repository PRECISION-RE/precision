use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use precision_clock::{Clock, SystemClock};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner,
};

use super::error::{PassFailure, PassFailureKind, PassStop};
use super::panic_message::panic_message;
use super::pass::Pass;
use super::pass_context::PassContext;
use super::pass_report::PassReport;
use crate::record::InFlightRecord;
use crate::selection::{PassSelection, PassTrigger};
use precision_clock::Deadline;

/// Runs passes with per-invocation containment and crash recording.
///
/// Every failed run returns a [`PassFailure`] with its identity and typed diagnostics.
/// Later passes remain runnable.
/// Panic containment requires unwinding rather than aborting.
#[derive(Debug, Clone)]
pub struct PassHost {
    bounds: ResourceBounds,
    selection: PassSelection,
    record: Arc<dyn InFlightRecord>,
    clock: Arc<dyn Clock>,
}

#[bon::bon]
impl PassHost {
    /// A host that runs the passes `selection` admits, under `bounds`, noting each run in `record`.
    ///
    /// The time budget of each run is measured on `clock`, the operating system clock by default.
    #[must_use]
    #[builder]
    pub fn new(
        bounds: ResourceBounds,
        selection: PassSelection,
        record: Arc<dyn InFlightRecord>,
        #[builder(default = Arc::new(SystemClock) as Arc<dyn Clock>)] clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            bounds,
            selection,
            record,
            clock,
        }
    }

    /// The selection of the host.
    #[must_use]
    pub const fn selection(&self) -> &PassSelection {
        &self.selection
    }

    /// Runs `pass` as started by `trigger`.
    ///
    /// The record is noted before execution and clearing is attempted after every completed outcome.
    /// A failed clear is retained alongside any primary pass failure.
    /// Output completed after the deadline is refused.
    /// A neutral stop clears the in-flight record without producing a report.
    ///
    /// # Errors
    ///
    /// [`PassFailure`] retains selection, record, panic, budget, resource or provider failure.
    pub fn run<P: Pass>(
        &self,
        pass: &P,
        trigger: PassTrigger,
    ) -> Result<ControlFlow<(), PassReport<P::Output>>, PassFailure> {
        self.run_with(pass, trigger, |context| pass.run(context))
    }

    /// Runs an invocation and its output projection inside the same containment and deadline.
    ///
    /// Record clearing follows the complete invocation, including projection refusals.
    /// A neutral stop clears the in-flight record without producing a report.
    ///
    /// # Errors
    ///
    /// [`PassFailure`] retains selection, record, panic, deadline and invocation failures.
    pub fn run_with<P: Pass, O>(
        &self,
        pass: &P,
        trigger: PassTrigger,
        invocation: impl FnOnce(&PassContext) -> Result<ControlFlow<(), O>, PassStop>,
    ) -> Result<ControlFlow<(), PassReport<O>>, PassFailure> {
        let deadline =
            Deadline::starting_with(Arc::clone(&self.clock), self.bounds.pass_time_budget());
        let context_deadline = deadline.clone();
        self.run_scoped(
            pass,
            trigger,
            &deadline,
            |declarations| {
                let owner = ResourceRunOwner::builder()
                    .bounds(&self.bounds)
                    .declarations(declarations)
                    .build();
                Ok(PassContext::builder()
                    .resources(owner.resources())
                    .deadline(context_deadline)
                    .build())
            },
            invocation,
        )
    }

    /// Contains a producer and projection under the caller's existing checked execution scope.
    ///
    /// Complete reach declarations are checked before invoking the producer.
    /// The caller retains its trusted run owner through final publication.
    /// A neutral stop clears the in-flight record without producing a report.
    ///
    /// # Errors
    /// Original selection, record, declaration, panic, resource or deadline refusal.
    pub fn run_with_context<P: Pass, O>(
        &self,
        pass: &P,
        trigger: PassTrigger,
        context: &PassContext,
        invocation: impl FnOnce(&PassContext) -> Result<ControlFlow<(), O>, PassStop>,
    ) -> Result<ControlFlow<(), PassReport<O>>, PassFailure> {
        self.run_scoped(
            pass,
            trigger,
            context.deadline(),
            |_| Ok(context.clone()),
            invocation,
        )
    }

    fn run_scoped<P: Pass, O>(
        &self,
        pass: &P,
        trigger: PassTrigger,
        deadline: &Deadline,
        setup: impl FnOnce(&BoundDeclarations) -> Result<PassContext, PassStop>,
        invocation: impl FnOnce(&PassContext) -> Result<ControlFlow<(), O>, PassStop>,
    ) -> Result<ControlFlow<(), PassReport<O>>, PassFailure> {
        let identity = pass.identity().clone();
        let fail = |kind: PassFailureKind| {
            PassFailure::builder()
                .identity(identity.clone())
                .kind(kind)
                .build()
        };

        self.selection
            .admit(&identity, trigger)
            .map_err(|refusal| fail(refusal.into()))?;
        self.record
            .begin(&identity)
            .map_err(|error| fail(error.into()))?;

        let started = deadline.elapsed();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut declarations = pass.resource_declarations();
            declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
            let context = setup(&declarations)?;
            context.resources().require_declarations(&declarations)?;
            context.checkpoint()?;
            let ControlFlow::Continue(output) = invocation(&context)? else {
                return Ok(ControlFlow::Break(()));
            };
            context.validate_completion()?;
            Ok(ControlFlow::Continue((output, context)))
        }));

        let result = match outcome {
            Err(payload) => Err(PassFailureKind::Panicked {
                message: panic_message(payload.as_ref()),
            }),
            Ok(Err(stop)) => Err(failure_from_stop(stop, deadline)),
            Ok(Ok(completed)) => Ok(completed),
        };

        let cleared = self.record.end(&identity);
        let elapsed = deadline.elapsed().saturating_sub(started);
        let result = match (result, &cleared) {
            (Ok(ControlFlow::Continue((output, context))), Ok(())) => context
                .validate_completion()
                .map(|()| ControlFlow::Continue(output))
                .map_err(|stop| failure_from_stop(stop, deadline)),
            (Ok(ControlFlow::Continue((output, _))), Err(_)) => Ok(ControlFlow::Continue(output)),
            (Ok(ControlFlow::Break(())), _) => Ok(ControlFlow::Break(())),
            (Err(cause), _) => Err(cause),
        };
        match (result, cleared) {
            (Err(kind), Err(error)) => Err(fail(kind).with_record_clear_failure(error)),
            (Err(kind), Ok(())) => Err(fail(kind)),
            (Ok(_), Err(error)) => Err(fail(error.into())),
            (Ok(ControlFlow::Break(())), Ok(())) => Ok(ControlFlow::Break(())),
            (Ok(ControlFlow::Continue(output)), Ok(())) => Ok(ControlFlow::Continue(
                PassReport::builder()
                    .identity(identity)
                    .output(output)
                    .elapsed(elapsed)
                    .build(),
            )),
        }
    }
}

fn failure_from_stop(stop: PassStop, deadline: &Deadline) -> PassFailureKind {
    match stop {
        PassStop::DeadlineReached => PassFailureKind::BudgetExceeded {
            budget: deadline.budget(),
            elapsed: deadline.elapsed(),
        },
        stop => PassFailureKind::Stopped(stop),
    }
}
