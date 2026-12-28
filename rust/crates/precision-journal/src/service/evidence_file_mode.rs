/// How a conflict read prepares the evidence of its examined analysis.
///
/// Only the review write needs the files, so a listing never encodes evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EvidenceFileMode {
    /// Examined analysis references only, no evidence files.
    Omit,
    /// Verify the memo and bind a human decision to the address the writer will store, without retaining files.
    Resolution,
    /// Examined analysis references with the evidence files, encoded under the configured write bounds.
    Include,
}
