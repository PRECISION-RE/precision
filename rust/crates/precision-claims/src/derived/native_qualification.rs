use super::{NativeQualificationRefusal, NativeReference, NativeReturnQuery};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Complete rooted-reference execution with explicit refused evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = NativeQualificationView)]
#[wire_source(error = NativeQualificationSourceError, constructed, buffered_error = NativeQualificationBufferedSourceError)]
pub struct NativeQualification {
    /// Every positively qualified instruction relation.
    pub references: Vec<NativeReference>,
    /// Complete direct-call queries, including absent and unmapped slots.
    pub return_reads: Vec<VirtualAddress>,
    /// Complete return-property selectors and consulted continuation decisions.
    pub return_queries: Vec<NativeReturnQuery>,
    /// Actual canonical image mapping used by every qualified relation and query.
    pub mapping: InputIdentity,
    /// Every typed qualification refusal.
    pub refusals: Vec<NativeQualificationRefusal>,
}
impl NativeQualification {
    /// Actual canonical image mapping used by every qualified relation and query.
    #[must_use]
    pub const fn mapping(&self) -> InputIdentity {
        self.mapping
    }

    /// Complete actual return-property selectors and consulted continuation decisions.
    #[must_use]
    pub fn return_queries(&self) -> &[NativeReturnQuery] {
        &self.return_queries
    }

    /// Every positively qualified instruction relation.
    #[must_use]
    pub fn references(&self) -> &[NativeReference] {
        &self.references
    }
    /// Complete direct-call queries, including absent and unmapped slots.
    #[must_use]
    pub fn return_reads(&self) -> &[VirtualAddress] {
        &self.return_reads
    }
    /// Every typed qualification refusal.
    #[must_use]
    pub fn refusals(&self) -> &[NativeQualificationRefusal] {
        &self.refusals
    }
}
