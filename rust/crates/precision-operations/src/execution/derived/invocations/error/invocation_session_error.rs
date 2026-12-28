use super::super::InvocationBinding;

/// Invocation view creation, mutation or continuation refusal.
#[derive(Debug, thiserror::Error)]
pub enum InvocationSessionError {
    /// The operating system could not supply a fresh session identity.
    #[error("invocation session entropy is unavailable")]
    Entropy(#[source] getrandom::Error),
    /// The mutation stamp has no representable successor.
    #[error("invocation mutation revision {revision} has no successor")]
    RevisionOverflow {
        /// Last committed mutation revision.
        revision: u64,
    },
    /// The invocation collection differs from the page's original observation view.
    #[error("invocation listing continuation is stale")]
    Stale {
        /// Requested original observation view.
        expected: InvocationBinding,
        /// Current atomic observation view.
        actual: InvocationBinding,
    },
}
