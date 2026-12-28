use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use crate::NamespaceSource;

/// Requested role, payload continuation and bounded output window.
#[derive(Debug, bon::Builder)]
pub struct PayloadPageRequest<Cursor> {
    pub(super) namespace: NamespaceId,
    pub(super) source: NamespaceSource,
    pub(super) binding: Option<InputIdentity>,
    pub(super) after: Option<Cursor>,
    pub(super) limit: usize,
}

impl<Cursor> PayloadPageRequest<Cursor> {
    /// Logical namespace whose selected production is inspected.
    #[must_use]
    pub const fn namespace(&self) -> NamespaceId {
        self.namespace
    }

    /// Independently retained production role requested by the caller.
    #[must_use]
    pub const fn source(&self) -> NamespaceSource {
        self.source
    }

    /// Previously issued role-specific payload binding, when resuming a listing.
    #[must_use]
    pub const fn binding(&self) -> Option<InputIdentity> {
        self.binding
    }

    /// Last consumed item position, borrowed from the caller's request.
    #[must_use]
    pub const fn after(&self) -> Option<&Cursor> {
        self.after.as_ref()
    }

    /// Maximum items the page may return.
    #[must_use]
    pub const fn limit(&self) -> usize {
        self.limit
    }
}
