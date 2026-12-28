use precision_abi::ParameterIndex;
use precision_binary_model::ElementCount;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Inconsistent independently resolved components of an explicitly fixed prototype.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Error,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "issue", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = PrototypeLayoutIssueView)]
pub enum PrototypeLayoutIssue {
    /// A typed parameter lies beyond the explicitly fixed list.
    #[error("parameter {} lies outside the fixed count {}", .index.get(), .count.get())]
    ParameterOutsideCount {
        /// Zero-based parameter identity.
        index: ParameterIndex,
        /// Exact resolved fixed parameter count.
        count: ElementCount,
    },
}
