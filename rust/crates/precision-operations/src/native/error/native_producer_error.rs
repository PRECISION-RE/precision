use thiserror::Error;

/// Actual hosted native recipe or complete namespace preparation refusal.
#[derive(Debug, Error)]
pub enum NativeProducerError {
    /// Native execution requires the loader's accepted image and backing.
    #[error("native input lacks an accepted loader invocation")]
    UnacceptedInput,
    /// Hosted inputs differ from the selected recipe.
    #[error("native recipe preparation refused")]
    Preparation(#[source] precision_journal::NativePreparationError),
    /// Admitted recipe storage could not be allocated.
    #[error("native recipe storage allocation failed")]
    RecipeAllocation(#[source] std::collections::TryReserveError),
    /// Original prepaid diagnostic backing or trusted extraction failed.
    #[error("selected producer prepaid text failed")]
    PrepaidText(#[from] precision_resource_bounds::ResourceTextError),
    /// An original diagnostic representation could not be inspected for retention admission.
    #[error("selected producer diagnostic formatting failed")]
    DiagnosticFormat(#[source] std::fmt::Error),
    /// Response codec measurement failed before publication.
    #[error("native response measurement failed")]
    ResponseMeasurement(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// Required native producer factory is not the registered implementation.
    #[error("selected native producer is unavailable")]
    UnavailableProducer {
        /// Exact required producer.
        producer: precision_claims::Producer,
    },
    /// Actual native implementation differs from the selected producer.
    #[error("selected native implementation changed; reselect the analysis to accept it")]
    ProducerChanged {
        /// Original selected producer.
        expected: precision_claims::Producer,
        /// Actual registered native implementation.
        actual: precision_claims::Producer,
    },
    /// Selected component has no justified finite cycle solver.
    #[error("selected producer dependency is unresolved")]
    Dependency(#[source] precision_journal::PendingCause),
    /// The stored output exceeds a per-namespace retention bound and is held without an attempt.
    #[error(
        "the stored output of the selected namespace exceeds the {bound} retention bound ({measure} against {limit}) and is held without an attempt; raise the bound, or recompute it with ProduceNativeAnalysis for its selected request"
    )]
    HeldAboveRetentionBound {
        /// The selected namespace held out of the run.
        namespace: precision_claims::NamespaceId,
        /// The bound the stored output exceeds.
        bound: precision_journal::RetentionLimit,
        /// The limit of that bound now.
        limit: u64,
        /// What the stored output holds, in the unit of that bound.
        measure: u64,
    },
    /// Complete semantic scheduling state already failed to stabilize.
    #[error("selected producer semantic state repeated")]
    RepeatedState {
        /// Exact selected recipe.
        namespace: precision_claims::NamespaceId,
        /// Complete semantic state identity, excluding routine derived increments.
        witness: precision_binary_model::InputIdentity,
    },
    /// Coordinator deadline or cumulative admission stopped work.
    #[error("selected producer coordination budget stopped")]
    Coordination(#[from] precision_pass_host::PassStop),
    /// Persisted native analysis configuration requires actual human origin.
    #[error("native analysis selection requires a human decision")]
    HumanSelectionRequired,
    /// One namespace has conflicting exact configuration records.
    #[error("native analysis selection configuration is refused")]
    Selection(#[from] precision_claims::SelectedAnalysisError),
    /// Retained recipe differs from actual reconstructible implementation state.
    #[error(
        "native recipe differs from actual implementation state; reselect the analysis to accept it"
    )]
    RecipeChanged {
        /// Offered exact recipe namespace.
        expected: precision_claims::NamespaceId,
        /// Actual server-owned recipe namespace.
        actual: precision_claims::NamespaceId,
    },
    /// An actual used provider cannot grant native authority.
    #[error("native provider attestation failed")]
    Attestation(#[from] super::ProviderAttestationError),
    /// The shared complete native configuration identity is refused.
    #[error("native recipe identity failed")]
    Identity(#[from] crate::NativeIdentityError),
    /// Native qualification or exact mapping identity is refused.
    #[error("native evidence qualification failed")]
    Qualification(#[from] precision_static_analysis::NativeQualificationError),
    /// Complete claim content cannot be admitted.
    #[error("native claim preparation failed")]
    Claim(#[from] precision_claims::ClaimError),
    /// Actual deterministic producer text violates a shared value invariant.
    #[error("native producer attribution failed")]
    Producer(#[from] precision_bounded_text::TextValueError),
    /// Namespace output cannot be exactly encoded.
    #[error("native namespace output encoding failed")]
    Record(#[from] precision_project_format::RecordError),
    /// A listing item's canonical identity cannot be counted.
    #[error("native listing identity emission failed")]
    ListingEmission(#[from] precision_project_format::EmissionError),
    /// Complete snapshot read-certificate admission failed.
    #[error("native namespace read-certificate preparation failed")]
    Certificate(#[from] precision_journal::DerivedError),
    /// Actual hosted cache identity differs from the exact preparation recipe.
    #[error("native preparation identity differs from its recipe")]
    PreparedIdentityChanged {
        /// Exact registered configuration identity digest.
        expected: precision_binary_model::InputIdentity,
        /// Exact configuration identity prepared by the actual host.
        actual: precision_binary_model::InputIdentity,
    },
    /// An accepted native invocation did not retain its required complete scope.
    #[error("native invocation has no complete namespace preparation")]
    MissingPreparation,
}

impl From<precision_journal::NativePreparationError> for NativeProducerError {
    fn from(source: precision_journal::NativePreparationError) -> Self {
        use precision_journal::NativePreparationError as Source;
        match source {
            Source::Attestation(cause) => Self::Attestation(cause),
            Source::Identity(cause) => Self::Identity(cause),
            Source::Qualification(cause) => Self::Qualification(cause),
            Source::Producer(cause) => Self::Producer(cause),
            Source::Claim(cause) => Self::Claim(cause),
            Source::Record(cause) => Self::Record(cause),
            Source::RecipeInput { .. } => Self::Preparation(source),
        }
    }
}
