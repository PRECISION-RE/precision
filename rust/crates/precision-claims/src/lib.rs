//! Claims about program elements, the arbitration policy and the pure resolver that computes effective values.

#![forbid(unsafe_code)]

mod arbitration;
mod claims;
mod dependencies;
mod derived;
mod facts;
mod identity_source;
mod merge;
mod policies;
mod provenance;
#[cfg(test)]
mod test_support;
mod value;

pub use arbitration::{
    BoundarySupport, BoundarySupportView, ClaimStanding, ClaimStandings, CommentEntry,
    CommentGroup, Conflict, ConflictCategory, ConflictCategoryView, ConflictId, ConflictOutcome,
    ConflictOutcomeView, ConflictRecord, ConflictStatus, ConflictView, ConstraintViolation,
    ConstraintViolationView, EffectiveValue, EffectiveValueView, NameSupport, PrimaryName,
    PrimaryNameView, Resolution, ResolutionAdmissionError, ResolvedFact, ScalarValue,
    ScalarValueView, ScopedResolvedFact, ScopedResolvedFacts, ValueSupport, ValueSupportView,
    refutes_closed_set, resolve, resolve_checked,
};
pub use claims::{
    Claim, ClaimContent, ClaimDecision, ClaimDecisionError, ClaimError, ClaimId, ClaimIdParseError,
    ClaimOwner, ClaimSourceFacts, ClaimSourceFactsError, ClaimSourceFactsVisitor, ClaimStatus,
};
#[doc(hidden)]
pub use claims::{
    ContentProjectionError, StoredAttributionIdentity, StoredClaimDeclaration,
    StoredClaimIdentityInputs, StoredClaimIdentityText, StoredClaimTextLeaf, StoredNativeSequence,
    StoredNativeValue, StoredTextReplayFailure,
};
pub use dependencies::DependencyIndex;
pub use derived::{
    AnalysisRequest, EvidenceAddress, EvidenceDigest, ExaminedAnalysis, ExaminedAnalysisError,
    ExaminedNamespace, ExaminedNamespaceEntry, ExaminedNamespaceReference, NamespaceEvidence,
    NamespaceId, NativeQualification, NativeQualificationRefusal, NativeReference,
    NativeReturnQuery, OutputScope, ReadCertificate, ReadObservation, ReadSelector,
    RealisationDigest, SelectedAnalysis, SelectedAnalysisError, SelectedAnalysisSet,
};
pub use facts::{AddressElement, Element, FactComponent, FactKey, FactKind};
pub use merge::MemberValueMerge;
pub use policies::{
    Combiner, KindPolicy, OverrideTarget, Policy, PolicyError, PolicyOverride, RankEntry,
    SourceActivation, SourceActivationOverride, SourceSelector,
};
pub use provenance::{
    EvidenceClass, EvidenceDetail, EvidenceDetailKind, ImageAnchor, Producer, ProducerName,
    ProducerNameKind, ProducerVersion, ProducerVersionKind, ProducerView, SourceClass,
};
pub use value::{
    CommentKind, CommentText, FactValue, FunctionBody, FunctionBodyError, NameRole, ReturnBehavior,
    SymbolName, SymbolNameKind,
};

pub use arbitration::{SetMember, SetMemberView, SetValue, SetValueView};
pub use value::{Membership, SetAssertion, SetExtent};

pub use arbitration::ConflictMember;
pub use value::{CrossReference, CrossReferenceKind, ReferenceAssertion};

pub use value::{ConventionAssertion, ConventionAssertionView};
pub use value::{SwitchEntryEncoding, SwitchLayout, SwitchLayoutError};

pub use value::{DataTypeAssertion, DataTypeAssertionView, PrototypeAssertion};

pub use arbitration::{DataLayoutIssue, DataLayoutIssueView, TypePropertySupport};
pub use arbitration::{PrototypeLayoutIssue, PrototypeLayoutIssueView, PrototypePropertySupport};
pub use arbitration::{ResolvedProperty, ResolvedPropertyView};

pub use arbitration::{ConflictError, ConflictIdParseError};

pub use arbitration::ConflictAcknowledgement;

pub use arbitration::ConflictAcknowledgementError;

pub use arbitration::{ConflictResolutionAction, ConflictResolutionError, resolution_repeats};

pub use derived::{
    AnalysisRequestSourceError, NamespaceIdSourceError, NativeReferenceSourceError,
    NativeReturnQuerySourceError, ReadObservationSourceError,
};
pub use derived::{
    FactKindSetSource, OutputScopeSourceError, OutputScopeSourceErrorAddressPayloadError,
    OutputScopeSourceErrorTypesPayloadError,
};
pub use provenance::ProducerSourceError;
