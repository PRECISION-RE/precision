use super::freshness_finding::FreshnessFinding;

/// Gap behind the newest version that a waiver accepts, with the reason it gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaivedFinding {
    /// Gap the waiver accepts.
    pub finding: FreshnessFinding,
    /// Technical reason recorded in the waiver.
    pub reason: String,
}
