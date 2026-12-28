use crate::NamespaceId;
use precision_binary_model::InputIdentity;
use thiserror::Error;

/// Structurally inconsistent original qualified evidence retained by a human decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExaminedAnalysisError {
    /// An analysis record names no qualified owner.
    #[error("examined analysis has no namespace evidence")]
    EmptyNamespaces,
    /// Namespace records repeat or are not in strict identity order.
    #[error("examined namespace {actual:?} does not follow {previous:?}")]
    NamespaceOrder {
        /// Preceding retained owner.
        previous: NamespaceId,
        /// Repeated or out-of-order owner.
        actual: NamespaceId,
    },
    /// An execution witness belongs to another store incarnation.
    #[error("examined namespace {namespace:?} belongs to a different incarnation")]
    IncarnationMismatch {
        /// Refused owner.
        namespace: NamespaceId,
        /// Incarnation of the examined coherent view.
        expected: InputIdentity,
        /// Incarnation of the retained execution.
        actual: InputIdentity,
    },
}
