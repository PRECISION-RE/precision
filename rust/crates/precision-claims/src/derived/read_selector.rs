use crate::{FactKey, FactKind, NamespaceId};
use precision_binary_model::{ImageStage, InputIdentity, VirtualAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Semantic query whose complete observed outcome supports one execution.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[wire_source(error = ReadSelectorSourceError, constructed, buffered_error = ReadSelectorBufferedSourceError)]
#[serde(tag = "query", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = ReadSelectorView)]
pub enum ReadSelector {
    /// Effective value, including ties, support and explicit absence.
    Fact {
        /// Exact independently resolved slot.
        fact: FactKey,
    },
    /// Complete matching key set and effective outcomes.
    Enumeration {
        /// Optional exact source input.
        input: Option<InputIdentity>,
        /// Optional addressed image stage.
        stage: Option<ImageStage>,
        /// Kind selected independently of displayed values.
        kind: FactKind,
    },
    /// Query that has no file-image counterpart under the actual mapping.
    Unmapped {
        /// Exact loaded input.
        input: InputIdentity,
        /// Actual runtime query.
        address: VirtualAddress,
        /// Complete immutable mapping identity.
        mapping: InputIdentity,
        /// Property queried independently of address translation.
        kind: FactKind,
    },
    /// Explicit upstream owner, status and certificate observation.
    Upstream {
        /// Exact producer recipe and scope.
        namespace: NamespaceId,
    },
    /// Explicit configured-view observation.
    Selection,
    /// Explicit arbitration-policy observation.
    Policy,
}
