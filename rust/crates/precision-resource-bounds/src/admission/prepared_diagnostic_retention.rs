use std::cell::Cell;

use super::diagnostic_continuation_state::DiagnosticContinuationState;

/// The original provider's authorization for the next final diagnostic output.
#[derive(Debug)]
pub struct PreparedDiagnosticRetention<'scope> {
    pub(super) registered: bool,
    pub(super) state: &'scope Cell<DiagnosticContinuationState>,
}

impl PreparedDiagnosticRetention<'_> {
    /// Selects final diagnostic retention after the last accepted output checkpoint.
    ///
    /// The original workspace applies this choice only once the provider returns.
    /// Unwinding leaves the original custody live.
    pub fn seal(&mut self) {
        if self.registered && self.state.get() == DiagnosticContinuationState::Active {
            self.state.set(DiagnosticContinuationState::SealRequested);
        }
    }
}
