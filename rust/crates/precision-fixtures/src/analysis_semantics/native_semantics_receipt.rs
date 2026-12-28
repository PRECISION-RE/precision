use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

use super::NativeSemanticsFixture;

/// Versioned complete native-output digest and the actual fixture coverage behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, bon::Builder)]
#[serde(deny_unknown_fields)]
pub struct NativeSemanticsReceipt {
    /// Semantics version compiled into the native composition.
    pub version: semver::Version,
    /// Digest over production namespace-content and complete evidence digests.
    pub digest: InputIdentity,
    /// Every admitted fixture, including its retained per-item refusals.
    pub fixtures: Vec<NativeSemanticsFixture>,
}
