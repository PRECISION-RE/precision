use crate::ArbitrationSnapshot;
use crate::service::ConflictFileRefusal;
use precision_project_format::ConflictFile;

/// Current arbitration and immutable review history from one committed store read.
#[derive(Debug, bon::Builder)]
pub struct ConflictSnapshot {
    arbitration: ArbitrationSnapshot,
    files: Vec<ConflictFile>,
    refusals: Vec<ConflictFileRefusal>,
}
impl ConflictSnapshot {
    /// Current evidence, policy and generation at the review history's same snapshot.
    #[must_use]
    pub const fn arbitration(&self) -> &ArbitrationSnapshot {
        &self.arbitration
    }
    /// Complete original review evidence in canonical conflict identifier order, readable files only.
    #[must_use]
    pub fn files(&self) -> &[ConflictFile] {
        &self.files
    }
    /// Retained review files that could not be read, each naming its conflict; the other conflicts stay in
    /// [`Self::files`].
    #[must_use]
    pub fn refusals(&self) -> &[ConflictFileRefusal] {
        &self.refusals
    }
    /// Gives up the snapshot and yields its refused review files with their typed causes.
    #[must_use]
    pub fn into_refusals(self) -> Vec<ConflictFileRefusal> {
        self.refusals
    }
}
