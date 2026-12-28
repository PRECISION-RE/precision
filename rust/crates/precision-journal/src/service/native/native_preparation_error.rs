use thiserror::Error;

use super::{NativeIdentityError, ProviderAttestationError};

/// Refusal to derive native preparation from the actual loaded input and providers.
#[derive(Debug, Error)]
pub enum NativePreparationError {
    /// A provider cannot attest its actual configuration.
    #[error("native provider attestation failed")]
    Attestation(#[from] ProviderAttestationError),
    /// The complete cache configuration cannot be represented.
    #[error("native cache identity failed")]
    Identity(#[from] NativeIdentityError),
    /// The actual mapping or qualification cannot be represented.
    #[error("native qualification failed")]
    Qualification(#[from] precision_static_analysis::NativeQualificationError),
    /// Producer identity or attribution is invalid.
    #[error("native producer text is invalid")]
    Producer(#[from] precision_bounded_text::TextValueError),
    /// Complete native claim construction was refused.
    #[error("native claim preparation failed")]
    Claim(#[from] precision_claims::ClaimError),
    /// Native output cannot be encoded.
    #[error("native output encoding failed")]
    Record(#[from] precision_project_format::RecordError),
    /// The recipe differs from the actual executing inputs.
    #[error("native recipe differs from actual preparation at {field}")]
    RecipeInput {
        /// The differing recipe field.
        field: &'static str,
    },
}
