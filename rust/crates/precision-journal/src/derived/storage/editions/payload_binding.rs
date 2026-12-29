use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use super::binding_integer::BindingInteger;
use crate::NamespaceSource;

/// Exact payload ownership independent of replaceable producing metadata.
#[derive(Debug, bon::Builder, serde::Serialize, precision_wire_model_derive::WireModel)]
#[wire(view = PayloadBindingView)]
pub(super) struct PayloadBinding {
    namespace: NamespaceId,
    source: NamespaceSource,
    content: InputIdentity,
    generation: BindingInteger,
    incarnation: InputIdentity,
}
