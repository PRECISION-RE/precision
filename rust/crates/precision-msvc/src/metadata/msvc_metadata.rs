use std::fmt::Debug;

use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::MsvcMetadataRecovery;

/// Replaceable recovery of MSVC metadata hypotheses under a shared pass budget.
pub trait MsvcMetadata: Debug + Send + Sync {
    /// Resource roles consumed by this provider's recovery paths.
    ///
    /// Undeclared accesses refuse the complete consuming run.
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        precision_resource_bounds::BoundDeclarations::default()
    }

    /// Complete immutable semantic attestation; unidentified implementations run uncached.
    fn reproducibility(&self) -> precision_reproducibility::ProviderReproducibility {
        precision_reproducibility::ProviderReproducibility::default()
    }

    /// Read an associated exception descriptor when its format is recognized.
    ///
    /// Unrecognized words return no descriptor; recognized malformed maps retain their typed error.
    ///
    /// # Errors
    ///
    /// A structural refusal or spent recovery bound.
    fn recover_exception(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<precision_cpp::ExceptionFunction>, crate::MsvcRecoveryError>;

    /// Read explicitly identified SEH4 scope indices when supported by the provider.
    ///
    /// # Errors
    ///
    /// A structural refusal or spent recovery bound.
    fn recover_seh4(
        &self,
        _image: &LoadedImage,
        _bytes: &[u8],
        _request: &crate::Seh4ScopeRequest<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<crate::Seh4ScopeTable>, crate::SehRecoveryError> {
        budget.checkpoint()?;
        Ok(None)
    }

    /// Recover class, virtual-table and throw evidence, retaining per-candidate refusals.
    ///
    /// # Errors
    ///
    /// A spent deadline or resource bound stops recovery.
    fn recover(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        budget: &mut PassBudget<'_>,
    ) -> Result<MsvcMetadataRecovery, PassStop>;
}
