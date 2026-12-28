use super::{ProviderAttestationError, ProviderRole};
use precision_reproducibility::{ProviderDescriptor, ProviderReproducibility};

pub(super) fn descriptor(
    reproducibility: ProviderReproducibility,
    provider: ProviderRole,
) -> Result<ProviderDescriptor, ProviderAttestationError> {
    match reproducibility {
        ProviderReproducibility::Attested(descriptor) => Ok(descriptor),
        ProviderReproducibility::Uncached(cause) => Err(ProviderAttestationError::builder()
            .provider(provider)
            .cause(cause)
            .build()),
    }
}
