use precision_claims::NamespaceId;

/// An original logical control does not belong to its requested namespace.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::storage::editions) enum ControlReadError {
    #[error("logical control key does not belong to namespace {namespace:?}")]
    Key { namespace: NamespaceId },
}
