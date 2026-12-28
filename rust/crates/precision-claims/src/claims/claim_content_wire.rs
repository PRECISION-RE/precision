use precision_attribution::TrackedAttribution;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::facts::{Element, FactKey};
use crate::provenance::{EvidenceClass, EvidenceDetail, ImageAnchor, Producer, SourceClass};
use crate::value::FactValue;

/// Fields of a claim content as stored, before the content is validated.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel, WireSource)]
#[serde(rename = "ClaimContent", deny_unknown_fields)]
#[wire(view = ClaimContentWireView)]
#[wire_source(error = ClaimContentWireSourceError, constructed, borrowed, buffered_error = ClaimContentWireBufferedSourceError)]
pub struct ClaimContentWire {
    pub(super) element: Element,
    pub(super) value: FactValue,
    pub(super) source: SourceClass,
    pub(super) producer: Producer,
    pub(super) attribution: TrackedAttribution,
    pub(super) evidence: EvidenceClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) anchor: Option<ImageAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) detail: Option<EvidenceDetail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) dependencies: Vec<FactKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) decision: Option<super::ClaimDecision>,
}
