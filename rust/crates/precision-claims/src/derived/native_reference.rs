use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::{
    CrossReference, CrossReferenceKind, EvidenceClass, FactKind, FactValue, Membership,
    OutputScope, ReferenceAssertion, SetAssertion, SetExtent, SourceClass,
};
use std::collections::BTreeSet;

/// Retained instruction reference witness, without independent qualification authority.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize, WireModel, WireSource,
)]
#[wire_source(error = NativeReferenceSourceError, constructed, borrowed, buffered_error = NativeReferenceBufferedSourceError)]
#[serde(deny_unknown_fields)]
#[wire(view = NativeReferenceView)]
pub struct NativeReference {
    input: InputIdentity,
    instruction: VirtualAddress,
    source: StageAddress,
    target: StageAddress,
    kind: CrossReferenceKind,
    bytes: Vec<u8>,
}

impl NativeReference {
    /// Source class of the claims the producer makes of a reference.
    pub const SOURCE: SourceClass = SourceClass::BinaryDerivedProof;
    /// Evidence class of those claims, whose reference is read from the instruction bytes.
    pub const EVIDENCE: EvidenceClass = EvidenceClass::Exact;

    /// Complete fact ownership of the native instruction-reference producer.
    #[must_use]
    pub fn output_scope(input: InputIdentity) -> OutputScope {
        OutputScope::Address {
            input,
            stage: precision_binary_model::ImageStage::FileImage,
            kinds: BTreeSet::from([FactKind::CallTargets, FactKind::CrossReferences]),
        }
    }

    /// Open semantic assertions corresponding to this reference record.
    ///
    /// The representations grant no independent qualification authority.
    #[must_use]
    pub fn values(&self) -> Vec<FactValue> {
        let assertion = ReferenceAssertion::builder()
            .reference(
                CrossReference::builder()
                    .target(self.target)
                    .kind(self.kind)
                    .build(),
            )
            .membership(Membership::Included)
            .build();
        let mut values = vec![FactValue::CrossReferences { assertion }];
        if self.kind == CrossReferenceKind::Call {
            values.push(FactValue::CallTargets {
                targets: SetAssertion::builder()
                    .members(BTreeSet::from([self.target]))
                    .extent(SetExtent::Open)
                    .build(),
            });
        }
        values
    }
    /// Exact source input.
    #[must_use]
    pub const fn input(&self) -> InputIdentity {
        self.input
    }
    /// Mapped source instruction.
    #[must_use]
    pub const fn source(&self) -> StageAddress {
        self.source
    }
    /// Actual instruction address.
    #[must_use]
    pub const fn instruction(&self) -> VirtualAddress {
        self.instruction
    }
    /// Mapped destination.
    #[must_use]
    pub const fn target(&self) -> StageAddress {
        self.target
    }
    /// Decoded reference semantics.
    #[must_use]
    pub const fn kind(&self) -> CrossReferenceKind {
        self.kind
    }
    /// Complete backed instruction bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
