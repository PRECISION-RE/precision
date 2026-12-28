use precision_claims::NamespaceId;
use precision_journal::RecoveryConfirmation;

/// The baseline confirmations one append carries: drifted outputs accepted as baselines, and candidates without a
/// baseline accepted as baselines.
#[derive(Debug, Default)]
pub(super) struct BaselineConfirmations {
    /// Namespaces whose drifted output is confirmed.
    pub(super) drifted: Vec<NamespaceId>,
    /// Candidates without a baseline, each bound to the candidate it names.
    pub(super) recovered: Vec<RecoveryConfirmation>,
}
