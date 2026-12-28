//! Drift of a published output: an output that differs from the confirmed output while its inputs are unchanged.

use super::PendingCause;
use precision_binary_model::InputIdentity;

/// The drift cause of an observed output; `None` when it is the confirmed output or the inputs it read changed.
#[must_use]
pub(crate) fn drift_cause(
    confirmed: InputIdentity,
    observed: InputIdentity,
    inputs_unchanged: bool,
) -> Option<PendingCause> {
    (inputs_unchanged && confirmed != observed).then_some(PendingCause::Drift {
        confirmed,
        observed,
    })
}
