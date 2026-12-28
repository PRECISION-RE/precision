use precision_binary_model::VirtualAddress;
use precision_loader::HostedInput;
use precision_resource_bounds::IdentityBounds;

use super::attested_native_providers::AttestedNativeProviders;
use super::{NativeIdentityError, NativeProviders, ProviderAttestationError};
use crate::CacheIdentity;

/// Cache identity of the report of one request, the single owner for the analysis that stores it and for its readers.
///
/// The inner refusal names a provider without attestation, whose report is never stored.
///
/// # Errors
///
/// Canonical identity encoding refusal.
pub(super) fn report_identity<'a>(
    providers: NativeProviders<'a>,
    loaded: &HostedInput,
    additional_entries: &[VirtualAddress],
    minimum_string_characters: u32,
    bounds: &IdentityBounds,
) -> Result<
    Result<(AttestedNativeProviders<'a>, CacheIdentity), ProviderAttestationError>,
    NativeIdentityError,
> {
    let attested = match providers.attest(loaded) {
        Ok(attested) => attested,
        Err(refused) => return Ok(Err(refused)),
    };
    let identity = attested.cache_identity(
        loaded.image().identity(),
        additional_entries,
        minimum_string_characters,
        bounds,
    )?;
    Ok(Ok((attested, identity)))
}
