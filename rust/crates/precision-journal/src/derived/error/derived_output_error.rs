use precision_binary_model::{InputIdentity, StageAddress};
use precision_claims::{
    ClaimId, CrossReferenceKind, EvidenceClass, FactKey, FactKind, OutputScope, Producer,
    SourceClass,
};
use thiserror::Error;

/// Exact recipe authority or native output qualification refusal.
#[derive(Debug, Error)]
pub enum DerivedOutputError {
    /// Offered report cache identity differs from the registered native recipe.
    #[error("native report cache identity differs from its recipe")]
    CacheIdentityMismatch,
    /// Offered report cache key names another catalogue incarnation.
    #[error("native report cache incarnation differs from its execution view")]
    CacheIncarnationMismatch {
        /// Incarnation of the qualified candidate view.
        expected: InputIdentity,
        /// Incarnation named by the offered cache key.
        actual: InputIdentity,
    },
    /// Offered report cache witness differs from the qualified native inputs.
    #[error("native report cache witness differs from its qualified inputs")]
    CacheWitnessMismatch {
        /// Witness derived from the actual qualified inputs.
        expected: InputIdentity,
        /// Witness named by the offered cache key.
        actual: InputIdentity,
    },
    /// Actual consulted continuation differs from the current resolved read.
    #[error("native continuation decision differs from its effective read")]
    NativeContinuation {
        /// Actual complete return-property query.
        selector: precision_claims::ReadSelector,
        /// Current resolved decision.
        expected_suppressed: bool,
        /// Decision consulted by the qualifier.
        actual_suppressed: bool,
    },
    /// Qualification used another image interpretation than the registered recipe.
    #[error("native qualification mapping differs from its recipe")]
    QualificationMapping {
        /// Registered exact file/runtime interpretation.
        expected: InputIdentity,
        /// Interpretation retained by the actual qualifier.
        actual: InputIdentity,
    },
    /// An actual native return-property query has no complete pass observation.
    #[error("native qualification query has no pass read witness")]
    MissingNativeRead {
        /// Actual mapped or explicitly unmapped query.
        selector: precision_claims::ReadSelector,
    },
    /// Recipe request names another input than its cache identity.
    #[error("derived recipe request input differs from its identity")]
    RecipeInput {
        /// Input retained by the cache identity.
        expected: InputIdentity,
        /// Input named by the reconstructible request.
        actual: InputIdentity,
    },
    /// Recipe request names another implementation than its cache identity.
    #[error("derived recipe request producer differs from its identity")]
    RecipeProducer {
        /// Producer retained by the cache identity.
        expected: Producer,
        /// Producer named by the request.
        actual: Producer,
    },
    /// Native registration declares another complete replaceable scope.
    #[error("derived native recipe scope differs from its qualification authority")]
    RecipeScope {
        /// Complete scope owned by this native qualifier.
        expected: OutputScope,
        /// Offered recipe scopes.
        actual: Vec<OutputScope>,
    },
    /// Assertion declares another source class than the native proof producer.
    #[error("derived native claim source class is not binary proof")]
    ClaimSource {
        /// Refused assertion.
        claim: ClaimId,
        /// Offered source class.
        actual: SourceClass,
    },
    /// Native assertion lacks exact instruction evidence.
    #[error("derived native claim evidence is not exact")]
    ClaimEvidence {
        /// Refused assertion.
        claim: ClaimId,
        /// Offered anchoring class.
        actual: EvidenceClass,
    },
    /// Assertion names an implementation outside the capability.
    #[error("derived claim producer differs from its capability")]
    ClaimProducer {
        /// Refused assertion.
        claim: ClaimId,
        /// Capability's implementation.
        expected: Producer,
        /// Assertion's implementation.
        actual: Producer,
    },
    /// Assertion addresses another input than the qualified execution.
    #[error("derived claim input differs from its capability")]
    ClaimInput {
        /// Refused assertion.
        claim: ClaimId,
        /// Qualified input.
        expected: InputIdentity,
        /// Assertion's input, absent for an independent type subject.
        actual: Option<InputIdentity>,
    },
    /// Assertion's fact lies outside the capability's declared scope.
    #[error("derived claim fact is outside its capability scope")]
    ClaimScope {
        /// Refused assertion.
        claim: ClaimId,
        /// Offered fact slot.
        fact: FactKey,
    },
    /// Native qualifier does not prove this assertion kind.
    #[error("derived claim kind has no native reference qualification")]
    ClaimKind {
        /// Refused assertion.
        claim: ClaimId,
        /// Offered semantic kind.
        kind: FactKind,
    },
    /// Assertion declares a dependency absent from the complete pass certificate.
    #[error("derived claim dependency has no pass read witness")]
    MissingDependencyRead {
        /// Refused assertion.
        claim: ClaimId,
        /// Missing observed fact slot.
        fact: FactKey,
    },
    /// Assertion has no matching backed instruction relation in the qualified execution.
    #[error("derived claim has no qualified native reference witness")]
    MissingReferenceWitness {
        /// Unwitnessed assertion.
        claim: ClaimId,
    },
    /// Complete native execution relation lacks its corresponding output assertion.
    #[error("qualified native reference has no corresponding output claim")]
    MissingReferenceClaim {
        /// Qualified input.
        input: InputIdentity,
        /// Actual mapped instruction.
        instruction: StageAddress,
        /// Actual mapped destination.
        target: StageAddress,
        /// Actual reference semantics.
        kind: CrossReferenceKind,
        /// Required semantic projection.
        fact_kind: FactKind,
    },
}
