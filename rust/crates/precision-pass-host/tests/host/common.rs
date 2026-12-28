//! Passes and hosts the tests share.

use std::sync::Arc;

use precision_clock::{Clock, SystemClock};
use precision_pass_host::{
    MemoryInFlightRecord, Pass, PassContext, PassHost, PassIdentity, PassSelection, PassStop,
};
use precision_resource_bounds::{BoundDeclarations, ResourceBounds};

/// Budget, in milliseconds, of the hosts whose budget is not what the test is about: far above any test run.
pub(crate) const GENEROUS_BUDGET_MS: u64 = 60_000;

/// A pass whose behaviour is the closure it is made of.
pub(crate) struct ScriptedPass<F> {
    identity: PassIdentity,
    script: F,
    declarations: BoundDeclarations,
}

impl<T, F: Fn(&PassContext) -> Result<T, PassStop>> ScriptedPass<F> {
    /// The bound is on the constructor so that the closure's parameter type is inferred from it.
    pub(crate) fn new(identity: PassIdentity, script: F) -> Self {
        Self {
            identity,
            script,
            declarations: BoundDeclarations::default(),
        }
    }

    pub(crate) fn declaring(mut self, declarations: BoundDeclarations) -> Self {
        self.declarations = declarations;
        self
    }
}

impl<T, F: Fn(&PassContext) -> Result<T, PassStop>> Pass for ScriptedPass<F> {
    type Output = T;

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> BoundDeclarations {
        self.declarations.clone()
    }

    fn run(&self, context: &PassContext) -> Result<std::ops::ControlFlow<(), T>, PassStop> {
        (self.script)(context).map(std::ops::ControlFlow::Continue)
    }
}

pub(crate) fn built_in(name: &str) -> PassIdentity {
    PassIdentity::built_in(name).unwrap()
}

pub(crate) fn extension(name: &str) -> PassIdentity {
    PassIdentity::extension(name).unwrap()
}

pub(crate) fn bounds_with_budget_ms(budget_ms: u64) -> ResourceBounds {
    ResourceBounds::builder()
        .pass_time_budget_ms(budget_ms)
        .build()
}

/// A host under the given bounds and selection, with the in-memory record it notes its runs in.
pub(crate) fn host(
    bounds: ResourceBounds,
    selection: PassSelection,
) -> (PassHost, Arc<MemoryInFlightRecord>) {
    host_with_clock(bounds, selection, Arc::new(SystemClock))
}

/// A host whose run budgets are measured on `clock`, with the in-memory record it notes its runs in.
pub(crate) fn host_with_clock(
    bounds: ResourceBounds,
    selection: PassSelection,
    clock: Arc<dyn Clock>,
) -> (PassHost, Arc<MemoryInFlightRecord>) {
    let record = Arc::new(MemoryInFlightRecord::new());
    (
        PassHost::builder()
            .bounds(bounds)
            .selection(selection)
            .clock(clock)
            .record(Arc::clone(&record) as Arc<_>)
            .build(),
        record,
    )
}

/// A host with a generous budget and the normal selection.
pub(crate) fn plain_host() -> (PassHost, Arc<MemoryInFlightRecord>) {
    host(
        bounds_with_budget_ms(GENEROUS_BUDGET_MS),
        PassSelection::normal(),
    )
}
