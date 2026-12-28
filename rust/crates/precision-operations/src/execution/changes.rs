use precision_claims::ClaimId;
use precision_journal::AppendOutcome;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::Operations;
use crate::{ChangeReceipt, OperationError};

impl<S: Store, V: VersionControl> Operations<S, V> {
    pub(super) fn change_receipt(
        &self,
        claim: Option<ClaimId>,
        outcome: AppendOutcome,
    ) -> Result<ChangeReceipt, OperationError> {
        let sequence = match outcome.sequence() {
            Some(sequence) => sequence,
            None => self.project.journal().last_sequence()?,
        };
        Ok(ChangeReceipt::builder()
            .maybe_claim(claim)
            .sequence(sequence)
            .build())
    }
}
