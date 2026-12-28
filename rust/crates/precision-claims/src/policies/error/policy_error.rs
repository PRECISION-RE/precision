use thiserror::Error;

use crate::facts::FactKind;
use crate::policies::Combiner;

/// Rejection of a policy that cannot combine the claims of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PolicyError {
    /// The combiner chosen for a kind of fact cannot combine claims of that kind.
    #[error("the combiner {} cannot combine {kind} claims", .combiner.name())]
    CombinerMismatch {
        /// Kind the policy is for.
        kind: FactKind,
        /// Combiner the policy names.
        combiner: Combiner,
    },
}
