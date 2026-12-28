/// Original account refusal during canonical emission.
pub(super) enum AccountFailure<Admission: std::error::Error + 'static> {
    /// Workspace admission refusal.
    Admission(Admission),
    /// Diagnostic custody preparation refusal.
    Diagnostic(super::super::DiagnosticPreparationError<Admission>),
    /// Ordinary source scratch preparation refusal.
    Scratch(super::super::ScratchReservationError<Admission>),
}
