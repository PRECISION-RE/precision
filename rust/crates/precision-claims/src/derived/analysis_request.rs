use crate::Producer;
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Reconstructible selected native invocation, independent of result storage.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize, WireModel, WireSource,
)]
#[wire_source(error = AnalysisRequestSourceError)]
#[serde(deny_unknown_fields)]
#[wire(view = AnalysisRequestView)]
pub struct AnalysisRequest {
    /// Exact original image bytes.
    pub input: InputIdentity,
    /// Registered implementation and complete version.
    pub producer: Producer,
    /// Explicit extra roots, interpreted as hypotheses.
    pub additional_entries: Vec<VirtualAddress>,
    /// String-candidate interpretation parameter.
    pub minimum_string_characters: u32,
}
