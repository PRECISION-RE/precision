use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;

use super::binding_integer::BindingInteger;
use crate::NamespaceSource;

/// Complete logical control and exact selected producing envelope in one physical family.
#[derive(Debug, bon::Builder, precision_wire_model_derive::WireModel)]
#[wire(view = MetadataBindingView)]
pub(super) struct MetadataBinding {
    namespace: NamespaceId,
    source: NamespaceSource,
    family: InputIdentity,
    control: InputIdentity,
    production: Option<InputIdentity>,
    bytes_verified: Option<bool>,
    retention_limit_value: Option<BindingInteger>,
}
