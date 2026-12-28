use std::cell::Cell;
use std::ops::ControlFlow;

use super::ProjectionError;

thread_local! {
    static ACTIVE_ROOTS: Cell<usize> = const { Cell::new(0) };
    static FIRST_FAULT: FirstFault = const {
        FirstFault {
            present: Cell::new(false),
            cause: Cell::new(ProjectionError::UnreportedTypedFailure),
            occurrence: Cell::new(None),
        }
    };
    static OCCURRENCE: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The first protocol fault of a root scope, with the innermost occurrence active when it occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Located {
    pub(crate) cause: ProjectionError,
    pub(crate) occurrence: Option<usize>,
}

impl Located {
    pub(crate) fn bare(cause: ProjectionError) -> Self {
        Self {
            cause,
            occurrence: None,
        }
    }
}

struct FirstFault {
    present: Cell<bool>,
    cause: Cell<ProjectionError>,
    occurrence: Cell<Option<usize>>,
}

impl FirstFault {
    fn located(&self) -> Option<Located> {
        self.present.get().then(|| self.recorded())
    }

    fn recorded(&self) -> Located {
        Located {
            cause: self.cause.get(),
            occurrence: self.occurrence.get(),
        }
    }

    fn record(&self, cause: ProjectionError) {
        if !self.present.get() {
            // The thread publishes the complete occurrence before its flag.
            self.cause.set(cause);
            self.occurrence.set(OCCURRENCE.with(Cell::get));
            self.present.set(true);
        }
    }
}

/// The fault representation retained by this caller's admitted result.
pub(crate) trait RootFault: Sized {
    fn pending() -> Option<Self>;
    fn record(cause: ProjectionError) -> Self;

    fn checkpoint() -> Result<ControlFlow<()>, Self> {
        if let Some(source) = Self::pending() {
            return Err(source);
        }
        if super::typed_failure_scope::pending_typed_failure() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(()))
    }
}

impl RootFault for Located {
    fn pending() -> Option<Self> {
        pending_located()
    }

    fn record(cause: ProjectionError) -> Self {
        record_located(cause)
    }
}

impl RootFault for ProjectionError {
    fn pending() -> Option<Self> {
        pending_fault()
    }

    fn record(cause: ProjectionError) -> Self {
        record_fault(cause)
    }
}

pub(crate) struct RootScope;

impl RootScope {
    pub(crate) fn is_active() -> bool {
        ACTIVE_ROOTS.with(Cell::get) != 0
    }

    pub(crate) fn enter() -> Self {
        ACTIVE_ROOTS.with(|depth| depth.set(depth.get() + 1));
        Self
    }
}

impl Drop for RootScope {
    fn drop(&mut self) {
        ACTIVE_ROOTS.with(|depth| {
            let remaining = depth.get() - 1;
            depth.set(remaining);
            if remaining == 0 {
                FIRST_FAULT.with(|fault| fault.present.set(false));
            }
        });
    }
}

/// Restores the enclosing occurrence when an indexed visit returns or unwinds.
pub(crate) struct OccurrenceScope(Option<usize>);

impl Drop for OccurrenceScope {
    fn drop(&mut self) {
        OCCURRENCE.with(|occurrence| occurrence.set(self.0));
    }
}

/// Runs one indexed occurrence visit; a fault first recorded inside it keeps this index.
#[doc(hidden)]
pub fn with_occurrence<R>(index: usize, operation: impl FnOnce() -> R) -> R {
    let _scope = enter_occurrence(index);
    operation()
}

pub(crate) fn enter_occurrence(index: usize) -> OccurrenceScope {
    OccurrenceScope(OCCURRENCE.with(|occurrence| occurrence.replace(Some(index))))
}

pub(crate) fn active_occurrence_index() -> Option<usize> {
    OCCURRENCE.with(Cell::get)
}

pub(crate) fn pending_located() -> Option<Located> {
    FIRST_FAULT.with(FirstFault::located)
}

pub(crate) fn has_pending_fault() -> bool {
    FIRST_FAULT.with(|fault| fault.present.get())
}

pub(crate) fn pending_fault() -> Option<ProjectionError> {
    FIRST_FAULT.with(|fault| fault.present.get().then(|| fault.cause.get()))
}

pub(crate) fn record_located(cause: ProjectionError) -> Located {
    if !RootScope::is_active() || super::typed_failure_scope::pending_typed_failure() {
        return Located::bare(cause);
    }
    FIRST_FAULT.with(|fault| {
        fault.record(cause);
        fault.recorded()
    })
}

pub(crate) fn record_fault(cause: ProjectionError) -> ProjectionError {
    if !RootScope::is_active() || super::typed_failure_scope::pending_typed_failure() {
        return cause;
    }
    FIRST_FAULT.with(|fault| {
        fault.record(cause);
        fault.cause.get()
    })
}
