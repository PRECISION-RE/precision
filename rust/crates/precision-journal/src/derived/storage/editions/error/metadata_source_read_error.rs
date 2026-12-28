use precision_claims::NamespaceId;

use super::super::metadata_part::MetadataPart;

/// A metadata source violates its exact single-row lookup.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::storage::editions) enum MetadataSourceReadError {
    #[error("namespace {namespace:?} metadata {part:?} row is missing")]
    Missing {
        namespace: NamespaceId,
        part: MetadataPart,
    },
    #[error("namespace {namespace:?} metadata {part:?} row has another key")]
    Key {
        namespace: NamespaceId,
        part: MetadataPart,
    },
    #[error("namespace {namespace:?} metadata {part:?} lookup returned more than one row")]
    Repeated {
        namespace: NamespaceId,
        part: MetadataPart,
    },
}
