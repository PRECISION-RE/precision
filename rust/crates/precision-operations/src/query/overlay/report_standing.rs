/// How an excluding claim stands against a direct transfer the report decoded.
///
/// The transfer counts as the statement the native analysis makes of it, whether or not that analysis is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::query) enum ReportStanding {
    /// It outranks the statement, so it excludes the transfer.
    Excludes,
    /// It does not, so the transfer is contested.
    Contests,
    /// It closes a call set of the slot the analysis states the call in, where the statement refutes it.
    Refuted,
}
