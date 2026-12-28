use precision_claims::NamespaceId;
use precision_project_format::RecordError;
use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

use super::CatalogRefusal;

/// Derived catalog integrity, admission or transaction refusal.
#[derive(Debug, Error)]
pub enum DerivedError {
    /// Identity emission completed without a complete catalogue census.
    #[error("catalogue identity has no completed census")]
    CatalogCensusIncomplete,
    /// The requested namespace operation has no verified metadata under the current pass memory.
    #[error("namespace metadata is unverified under the current pass memory: {outcome:?}")]
    NamespaceUnverified {
        /// Exact namespace, operation, limit and labelled admission figure.
        outcome: crate::NamespaceUnverified,
    },
    /// Producing resource evidence fails its namespace contract.
    #[error("derived resource attestation is inconsistent")]
    Attestation(#[source] precision_error_cause::Cause<Box<super::DerivedAttestationError>>),
    /// Original qualified review evidence is structurally inconsistent.
    #[error("derived examined analysis is inconsistent")]
    ExaminedAnalysis(
        #[source] precision_error_cause::Cause<Box<precision_claims::ExaminedAnalysisError>>,
    ),
    /// Native recipe or output fails its exact qualification contract.
    #[error("derived native output admission refused")]
    Output(#[source] precision_error_cause::Cause<Box<super::DerivedOutputError>>),
    /// Complete claim dependencies exceed the current resource policy.
    #[error("derived claim {claim} exceeds its resource budget")]
    ClaimAdmission {
        /// Exact assertion refused by configured admission.
        claim: precision_claims::ClaimId,
        /// Original native resource cause.
        #[source]
        source: ResourceBoundError,
    },
    /// Prospective component condensation has no dependency-ready component.
    #[error("derived component order has no ready scope")]
    ComponentOrder {
        /// Complete remaining scopes in deterministic component order.
        namespaces: Vec<NamespaceId>,
    },
    /// A current scope lacks its accepted execution view.
    #[error("current namespace {namespace:?} has no accepted execution view")]
    MissingExecutionView {
        /// Refused current scope.
        namespace: NamespaceId,
    },
    /// A current native scope lacks its actual qualification record.
    #[error("current namespace {namespace:?} has no native qualification")]
    MissingQualification {
        /// Refused current scope.
        namespace: NamespaceId,
    },
    /// The selection set a drift confirmation writes is refused.
    #[error("the selection set of a drift confirmation is refused")]
    SelectedAnalysis(#[from] precision_claims::SelectedAnalysisError),
    /// A drift confirmation names a namespace that is not pending drift; the state it holds is named.
    #[error("derived namespace {namespace:?} is not pending drift: its state is {state}")]
    NotPendingDrift {
        /// Namespace the confirmation names.
        namespace: NamespaceId,
        /// State the namespace holds.
        state: String,
    },
    /// A recovery confirmation names a namespace that holds no candidate without a baseline; its state is named.
    #[error(
        "derived namespace {namespace:?} is not a candidate without a baseline: its state is {state}"
    )]
    NotPendingRecovery {
        /// Namespace the confirmation names.
        namespace: NamespaceId,
        /// State the namespace holds.
        state: String,
    },
    /// A recovery confirmation is bound to another candidate than the one the namespace holds.
    #[error(
        "derived namespace {namespace:?} holds candidate {held} but the confirmation is bound to {requested}"
    )]
    RecoveryCandidateChanged {
        /// Namespace the confirmation names.
        namespace: NamespaceId,
        /// Candidate content digest the confirmation names.
        requested: precision_binary_model::InputIdentity,
        /// Candidate content digest the namespace holds.
        held: Box<precision_binary_model::InputIdentity>,
    },
    /// A recovery confirmation is bound to another evidence than the one the candidate holds.
    #[error(
        "derived namespace {namespace:?} holds other evidence than the confirmation is bound to"
    )]
    RecoveryEvidenceChanged {
        /// Namespace the confirmation names.
        namespace: NamespaceId,
    },
    /// An item part of a namespace was requested from a catalogue that left it in the store.
    #[error("derived namespace {namespace:?} has no {part} loaded in this catalogue")]
    ItemsNotLoaded {
        /// Namespace whose part is not loaded.
        namespace: NamespaceId,
        /// Name of the part that is not loaded.
        part: &'static str,
    },
    /// The catalogue root total differs from the bytes of the namespace rows it accounts for.
    #[error("derived catalogue root total {expected} differs from its rows, {actual} bytes")]
    CumulativeBytesMismatch {
        /// Total the root row records.
        expected: u64,
        /// Total of the stored namespace rows.
        actual: u64,
    },
    /// A header's evidence memo is present exactly when its qualification is absent, or the reverse.
    #[error(
        "derived namespace {namespace:?} has an evidence memo that disagrees with its qualification"
    )]
    EvidenceMemoInconsistent {
        /// Namespace whose header disagrees with itself.
        namespace: NamespaceId,
    },
    /// The evidence encoded for a review write does not carry the address of the stored memo.
    #[error("derived namespace {namespace:?} evidence does not match its stored address")]
    EvidenceMemoMismatch {
        /// Namespace whose evidence changed since its publication.
        namespace: NamespaceId,
    },
    /// Complete dependency-graph work refused actual host-style resource admission.
    #[error("derived graph processing refused")]
    Graph(#[from] precision_pass_host::PassStop),
    /// Identity or catalog encoding failed.
    #[error("derived identity encoding failed")]
    Encoding(#[from] RecordError),
    /// Canonical scoped identity emission failed.
    #[error("derived identity emission failed")]
    IdentityEmission(#[from] precision_project_format::EmissionError),
    /// Canonical scoped record measurement failed.
    #[error("derived record measurement failed")]
    RecordEmission(#[source] precision_project_format::EmissionError),
    /// A witness traversal claimed a typed stop without returning its cause.
    #[error("a witness traversal did not report its typed stop")]
    UnreportedWitnessStop,
    /// A checked emission claimed a typed stop without returning its cause.
    #[error("a checked emission did not report its typed stop")]
    UnreportedEmissionStop,
    /// Scoped projection or workspace refusal.
    #[error("derived source projection refused")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// Identity source machinery failure.
    #[error("identity source traversal refused")]
    IdentitySource(#[source] precision_binary_model::InputIdentitySourceError),
    /// Decimal source machinery failure.
    #[error("decimal source traversal refused")]
    DecimalSource(#[source] precision_decimal_integer::DecimalSourceError),
    /// Candidate preparation failed before publication.
    #[error("derived candidate preparation refused")]
    CandidatePreparation(
        #[source] precision_error_cause::Cause<Box<dyn std::error::Error + Send + Sync>>,
    ),
    /// Catalog could not be decoded.
    #[error("derived catalog decoding failed")]
    Decoding(#[source] serde_json::Error),
    /// The bounded validation of a stored row found its bytes are not a value of the model that declares them.
    ///
    /// The cause names the stage that refused: the document, the model or the emission.
    #[error("a stored derived row is refused by its model")]
    StoredRow(#[source] precision_error_cause::Cause<Box<dyn std::error::Error + Send + Sync>>),
    /// A source model refusal whose cause does not establish stored damage.
    #[error("a stored source model could not establish its disposition")]
    SourceInspection {
        /// Borrowed model inspection of the original cause.
        classification: precision_wire_model::SourceFailureClass,
        /// Complete original source error.
        #[source]
        source: precision_error_cause::Cause<Box<dyn std::error::Error + Send + Sync>>,
    },
    /// A retained source inspection whose disposition does not establish damage.
    #[error("a stored source model could not establish its disposition")]
    RetainedSourceInspection {
        /// Borrowed model inspection of the original cause.
        classification: precision_wire_model::SourceFailureClass,
        /// Original cause and its retained backing.
        #[source]
        source: super::StoredRowCause,
    },
    /// The first stored model inspection refused before any replay.
    #[error("the stored source model did not validate")]
    InitialStoredModelInspection {
        /// Disposition of the original model cause.
        classification: precision_wire_model::SourceFailureClass,
        /// Original typed refusal and its retained backing.
        #[source]
        source: super::StoredRowCause,
    },
    /// A verified reverse index names a stored Claim whose identifier disagrees with its content.
    #[error("the stored Claim at its verified index does not derive its identifier")]
    StoredClaimIdentity(#[source] super::StoredClaimIdentityFailure),
    /// The exact stored Claim identity rejection needs an independent index proof.
    #[error("the stored Claim identity requires reverse index verification")]
    ClaimIdentityRevalidation(#[source] super::StoredClaimIdentityFailure),
    /// A completed reverse lookup found an invalid Claim object at the exact item key.
    #[error("the indexed Claim has an invalid object shape")]
    StoredClaimShape(#[source] super::StoredClaimShapeFailure),
    /// The first Claim object refusal needs a new check in the writer.
    #[error("the stored Claim object requires reverse index verification")]
    ClaimShapeRevalidation(#[source] super::StoredClaimShapeFailure),
    /// Stored-row cause backing has no representable layout.
    #[error("stored-row cause layout cannot be represented")]
    StoredCauseLayout,
    /// The admitted stored-row cause backing could not be allocated.
    #[error("stored-row cause backing allocation failed")]
    StoredCauseAllocation(#[source] triomphe::AllocError),
    /// A source inspection claimed a stop without retaining its cause.
    #[error("a stored source inspection stopped without its original failure")]
    UnreportedSourceInspection,
    /// Fixed stored-source refusal retained without allocating its diagnostic.
    #[error("a stored derived row is refused by its model")]
    StoredSource(
        #[source]
        precision_project_format::StoredRootError<
            std::convert::Infallible,
            std::convert::Infallible,
        >,
    ),
    /// Initial syntax refusal from an attestation whose immutable key and producing binding match.
    #[error(transparent)]
    StoredAttestationSyntax(crate::StoredAttestationSyntax),
    /// Initial syntax refusal from the exact logical control key of a namespace.
    #[error(transparent)]
    StoredControlSyntax(crate::StoredControlSyntax),
    /// Source failure after the stored row passed its initial validation.
    #[error("a validated stored source could not be replayed")]
    SourceReplay(
        #[source]
        precision_project_format::StoredRootError<
            std::convert::Infallible,
            std::convert::Infallible,
        >,
    ),
    /// Catalog is not in its exact deterministic encoding.
    #[error("derived catalog encoding is not canonical")]
    NonCanonical,
    /// Previously initialized catalog is absent.
    #[error("derived catalog metadata is missing")]
    MissingCatalog,
    /// The exact root lookup delivered a different key.
    #[error("the store supplied a different key for the selected catalogue root")]
    CatalogRootKeyMismatch,
    /// The catalogue holds no header for the namespace a listing names.
    #[error("derived catalog holds no header for namespace {namespace:?}")]
    MissingNamespace {
        /// Namespace the listing names.
        namespace: precision_claims::NamespaceId,
    },
    /// A page cursor was issued under a content or revision binding that the catalogue no longer has.
    #[error("the listing changed since its page cursor was issued; list again from the first page")]
    StaleCursor,
    /// The catalog root counts a number of namespace headers that the store does not hold.
    #[error("derived catalog root counts {expected} namespaces but {actual} headers are stored")]
    NamespaceCountMismatch {
        /// Count the root row records.
        expected: u64,
        /// Count of header rows read back.
        actual: u64,
    },
    /// A family generation to seal has no descriptor in the family directory.
    #[error("family generation {generation} is not listed in the family directory")]
    UnknownFamily {
        /// The generation named.
        generation: u64,
    },
    /// A family generation to seal is already sealed.
    #[error("family generation {generation} is already sealed")]
    FamilyAlreadySealed {
        /// The generation named.
        generation: u64,
    },
    /// No family generation number follows the newest one.
    #[error("no family generation number follows the newest generation")]
    GenerationsExhausted,
    /// A namespace route names a family that is not active: sealed, or not listed in the family directory.
    #[error(
        "derived namespace {namespace:?} is routed to family generation {generation}, which is not active"
    )]
    RouteToInactiveFamily {
        /// Namespace whose route is refused.
        namespace: precision_claims::NamespaceId,
        /// The generation the route names.
        generation: u64,
    },
    /// A namespace route names a family whose header table holds no header of the namespace.
    #[error("derived namespace {namespace:?} has a route but its family holds no header for it")]
    RouteWithoutHeader {
        /// Namespace whose route is refused.
        namespace: precision_claims::NamespaceId,
    },
    /// A header row of an active family is named by no route.
    #[error("derived namespace {namespace:?} has a header in an active family but no route to it")]
    HeaderWithoutRoute {
        /// Namespace whose header is refused.
        namespace: precision_claims::NamespaceId,
    },
    /// A row of an index table names a namespace whose route points at another family.
    #[error(
        "derived namespace {namespace:?} has an index row in family generation {found} but is routed to {routed}"
    )]
    RowOutsideRoute {
        /// Namespace the row names.
        namespace: precision_claims::NamespaceId,
        /// Generation of the family that holds the row.
        found: u64,
        /// Generation the namespace's route names.
        routed: u64,
    },
    /// An item row of a namespace has a key that does not name its item, or a kind no row owns.
    #[error("derived namespace {namespace:?} has an item row whose key does not name it")]
    RowKeyMismatch {
        /// Namespace whose row is refused.
        namespace: precision_claims::NamespaceId,
    },
    /// The item rows of a namespace do not hash to its header digest.
    #[error("derived namespace {namespace:?} has item rows that do not match its header digest")]
    ContentDigestMismatch {
        /// Namespace whose rows are refused.
        namespace: precision_claims::NamespaceId,
        /// Digest the header records.
        expected: precision_binary_model::InputIdentity,
        /// Digest of the rows read back.
        actual: Box<precision_binary_model::InputIdentity>,
    },
    /// A claim of a namespace has no owner or element index row.
    #[error("derived namespace {namespace:?} has a claim without its index rows")]
    MissingIndexRow {
        /// Namespace whose index is incomplete.
        namespace: precision_claims::NamespaceId,
    },
    /// An index row names a namespace whose claims do not account for it.
    #[error(
        "derived namespace {namespace:?} has an index row that none of its claims accounts for"
    )]
    UnaccountedIndexRow {
        /// Namespace the row names.
        namespace: precision_claims::NamespaceId,
    },
    /// A table holds a row count that the namespace headers do not account for.
    #[error("{table} holds {actual} rows where the namespace headers account for {expected}")]
    IndexRowCountMismatch {
        /// Table whose count differs.
        table: String,
        /// Count the headers account for.
        expected: u64,
        /// Count of rows stored.
        actual: u64,
    },
    /// An optional write was declined: it would take the catalogue past what its limits allow or what it held.
    #[error(transparent)]
    CatalogOverLimit(CatalogRefusal),
    /// A write the canonical state requires added a header or output bytes.
    #[error("a required derived catalogue write grew the {figure} from {before} to {after}")]
    RequiredWriteGrows {
        /// The figure the write grew.
        figure: &'static str,
        /// The figure before the write.
        before: u64,
        /// The figure after it.
        after: u64,
    },
    /// A write the canonical state requires stored a state slot larger than the reserve set aside for its header.
    #[error(
        "a required derived catalogue write stored {slot} bytes of state for {namespace:?}, beyond the {reserve} reserved"
    )]
    RequiredSlotBeyondReserve {
        /// Namespace whose slot is beyond its reserve.
        namespace: precision_claims::NamespaceId,
        /// Bytes of the slot the write stores.
        slot: u64,
        /// Bytes reserved for it.
        reserve: u64,
    },
    /// A cause a producer asked the journal to record is not one the journal admits.
    #[error("derived namespace {namespace:?} cannot be pending: {reason}")]
    PendingCauseRefused {
        /// Namespace the cause was offered for.
        namespace: precision_claims::NamespaceId,
        /// Why the cause is refused.
        reason: &'static str,
    },
    /// The item rows of a namespace do not match its header counts.
    #[error("derived namespace {namespace:?} has item rows that its header does not count")]
    IncompleteNamespace {
        /// Namespace whose rows are incomplete.
        namespace: precision_claims::NamespaceId,
    },
    /// A measure a header records differs from the one its item rows give.
    #[error(
        "derived namespace {namespace:?} records a {measure} of {recorded}, its rows give {walked}"
    )]
    NamespaceMeasureMismatch {
        /// Namespace whose header misstates the measure.
        namespace: precision_claims::NamespaceId,
        /// Measure the header records.
        measure: &'static str,
        /// Value the header records.
        recorded: u64,
        /// Value the walk of the rows gives.
        walked: u64,
    },
    /// A retained root has no initialization marker.
    #[error("derived catalog initialization marker is missing")]
    MissingInitializationMarker,
    /// Initialization marker differs from its exact admitted representation.
    #[error("derived catalog initialization marker is invalid")]
    InvalidInitializationMarker {
        /// Digest of the refused marker bytes.
        actual: precision_binary_model::InputIdentity,
    },
    /// Fresh incarnation could not be issued.
    #[error("derived incarnation entropy failed")]
    Entropy(#[source] getrandom::Error),
    /// Derived counter has no successor.
    #[error("derived revision exhausted")]
    RevisionExhausted,
    /// Checked accounting cannot represent the complete attempt.
    #[error("derived accounting overflows at {current} plus {additional}")]
    AccountingOverflow {
        /// Accumulated amount.
        current: u64,
        /// Additional amount.
        additional: u64,
    },
    /// Configured resource admission refused the complete catalog.
    #[error("derived resource admission refused")]
    Bound(#[from] ResourceBoundError),
    /// Temporary classification inside a catalogue census. The caller's account refused
    /// the work, independently of the per-namespace policy that determines the view.
    #[error("the caller refused catalogue work")]
    CensusAdmission(#[source] ResourceBoundError),
    /// A retained result had no live account registration to transfer.
    #[error("retained result has no live memory registration")]
    RetainedMemoryRegistrationMissing,
    /// The bounded metadata window could not allocate its admitted fixed positions.
    #[error("namespace metadata page cannot allocate {entries} positions")]
    MetadataPageAllocation {
        /// Number of admitted logical namespace positions requested.
        entries: u64,
        /// Original allocator refusal.
        #[source]
        source: std::collections::TryReserveError,
    },
    /// An admitted catalogue plan could not allocate its positions.
    #[error("catalogue plan cannot allocate its admitted positions")]
    CatalogPlanAllocation {
        /// Original allocator refusal.
        #[source]
        source: std::collections::TryReserveError,
    },
    /// The allocator refused an admitted raw resume key's backing owner.
    #[error("catalogue scan cannot allocate its admitted resume key owner")]
    RawResumeKeyAllocation(#[source] triomphe::AllocError),
    /// An admitted namespace assessment could not allocate its outcome storage.
    #[error("namespace assessment cannot allocate its admitted outcomes")]
    NamespaceAssessmentAllocation {
        /// Original allocator refusal.
        #[source]
        source: std::collections::TryReserveError,
    },
    /// Source model refused workspace without a separately recorded pass cause.
    #[error("derived source workspace admission refused")]
    SourceScratch(#[source] precision_wire_model::ScratchRefusal),
    /// Publication token belongs to a different recipe.
    #[error("producer capability does not own namespace {namespace:?}")]
    Capability {
        /// Refused namespace.
        namespace: NamespaceId,
    },
    /// Candidate reads differ from its actual execution view.
    #[error("namespace {namespace:?} has inconsistent observed reads")]
    Certificate {
        /// Refused recipe and scope.
        namespace: NamespaceId,
    },
}

impl DerivedError {
    /// Whether this refusal is a resource limit or a failure of the machinery rather than established damage of the
    /// stored catalogue: a bound, graph work, projection, entropy, or checked accounting.
    #[must_use]
    pub const fn is_resource_refusal(&self) -> bool {
        matches!(
            self,
            Self::Bound(_)
                | Self::CensusAdmission(_)
                | Self::RetainedMemoryRegistrationMissing
                | Self::Projection(_)
                | Self::IdentitySource(_)
                | Self::DecimalSource(_)
                | Self::UnreportedEmissionStop
                | Self::UnreportedWitnessStop
                | Self::UnreportedSourceInspection
                | Self::StoredCauseLayout
                | Self::StoredCauseAllocation(_)
                | Self::MetadataPageAllocation { .. }
                | Self::CatalogPlanAllocation { .. }
                | Self::RawResumeKeyAllocation(_)
                | Self::NamespaceAssessmentAllocation { .. }
                | Self::SourceScratch(_)
                | Self::NamespaceUnverified { .. }
                | Self::CatalogOverLimit(_)
                | Self::ClaimAdmission { .. }
                | Self::Graph(_)
                | Self::Entropy(_)
                | Self::AccountingOverflow { .. }
                | Self::RevisionExhausted
                | Self::StoredSource(precision_project_format::StoredRootError::Source {
                    source: precision_project_format::SourceError::UnreportedTypedFailure,
                })
                | Self::SourceReplay(precision_project_format::StoredRootError::Source {
                    source: precision_project_format::SourceError::UnreportedTypedFailure,
                })
        )
    }

    /// Whether this refusal lacks evidence for damage attribution without a verified scope.
    #[must_use]
    pub const fn prevents_damage_attribution(&self) -> bool {
        // TODO: Require stored-owner and phase evidence before attributing any rejection as damage.
        self.is_resource_refusal()
            || matches!(
                self,
                Self::SourceInspection { .. }
                    | Self::RetainedSourceInspection { .. }
                    | Self::InitialStoredModelInspection { .. }
                    | Self::ClaimIdentityRevalidation(_)
                    | Self::ClaimShapeRevalidation(_)
                    | Self::StoredClaimShape(_)
                    | Self::StoredClaimIdentity(_)
                    | Self::StoredAttestationSyntax(_)
                    | Self::StoredControlSyntax(_)
                    | Self::CatalogRootKeyMismatch
                    | Self::SourceReplay(_)
                    | Self::StoredSource(_)
            )
    }

    pub(crate) fn establishes_namespace_damage(
        &self,
        namespace: &precision_claims::NamespaceId,
        generation: crate::FamilyGeneration,
    ) -> bool {
        self.proved_namespace_owner().map_or_else(
            || !self.prevents_damage_attribution(),
            |owner| owner == (namespace, &generation),
        )
    }

    pub(crate) const fn proved_namespace_owner(
        &self,
    ) -> Option<(&precision_claims::NamespaceId, &crate::FamilyGeneration)> {
        match self {
            Self::StoredAttestationSyntax(proof) => Some(proof.owner()),
            Self::StoredControlSyntax(proof) => Some(proof.owner()),
            Self::StoredClaimIdentity(proof) => Some((proof.namespace(), proof.generation())),
            Self::StoredClaimShape(proof) => Some((proof.namespace(), proof.generation())),
            _ => None,
        }
    }
}

impl From<super::DerivedAttestationError> for DerivedError {
    fn from(source: super::DerivedAttestationError) -> Self {
        Self::Attestation(Box::new(source).into())
    }
}

impl From<super::DerivedOutputError> for DerivedError {
    fn from(source: super::DerivedOutputError) -> Self {
        Self::Output(Box::new(source).into())
    }
}

impl From<precision_claims::ExaminedAnalysisError> for DerivedError {
    fn from(source: precision_claims::ExaminedAnalysisError) -> Self {
        Self::ExaminedAnalysis(Box::new(source).into())
    }
}

impl From<precision_resource_bounds::ResourceRunError> for DerivedError {
    fn from(cause: precision_resource_bounds::ResourceRunError) -> Self {
        match cause {
            precision_resource_bounds::ResourceRunError::Resource(cause) => Self::Bound(cause),
            cause => Self::Graph(precision_pass_host::PassStop::from(cause)),
        }
    }
}
