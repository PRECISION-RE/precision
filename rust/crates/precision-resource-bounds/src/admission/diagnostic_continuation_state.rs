use std::cell::Cell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DiagnosticContinuationState {
    Pending,
    Active,
    SealRequested,
    Finished,
    FinishedWithSeal,
    Aborted,
}

pub(super) struct DiagnosticContinuationGuard<'state>(&'state Cell<DiagnosticContinuationState>);

impl<'state> DiagnosticContinuationGuard<'state> {
    pub(super) fn enter(state: &'state Cell<DiagnosticContinuationState>) -> Self {
        state.set(DiagnosticContinuationState::Active);
        Self(state)
    }

    pub(super) fn finish(self) {
        self.0.set(match self.0.get() {
            DiagnosticContinuationState::SealRequested => {
                DiagnosticContinuationState::FinishedWithSeal
            }
            _ => DiagnosticContinuationState::Finished,
        });
    }
}

impl Drop for DiagnosticContinuationGuard<'_> {
    fn drop(&mut self) {
        if matches!(
            self.0.get(),
            DiagnosticContinuationState::Active | DiagnosticContinuationState::SealRequested
        ) {
            self.0.set(DiagnosticContinuationState::Aborted);
        }
    }
}
