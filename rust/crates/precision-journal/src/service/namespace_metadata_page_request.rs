use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use crate::NamespaceSource;

/// Selected metadata role, complete continuation identity and logical namespace window.
#[derive(Debug, bon::Builder)]
pub struct NamespaceMetadataPageRequest {
    pub(crate) source: NamespaceSource,
    pub(crate) binding: Option<InputIdentity>,
    pub(crate) after: Option<NamespaceId>,
    pub(crate) limit: usize,
}

impl NamespaceMetadataPageRequest {
    /// Independently retained production role.
    #[must_use]
    pub const fn source(&self) -> NamespaceSource {
        self.source
    }

    /// Complete metadata identity carried by a previous page.
    #[must_use]
    pub const fn binding(&self) -> Option<InputIdentity> {
        self.binding
    }

    /// Last logical namespace consumed by the caller.
    #[must_use]
    pub const fn after(&self) -> Option<NamespaceId> {
        self.after
    }

    /// Maximum number of namespace metadata sources in this page.
    #[must_use]
    pub const fn limit(&self) -> usize {
        self.limit
    }
}
