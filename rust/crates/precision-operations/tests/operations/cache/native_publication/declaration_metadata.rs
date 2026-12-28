use precision_binary_model::VirtualAddress;
use precision_clock::ManualClock;
use precision_loader::LoadedImage;
use precision_msvc::{MsvcMetadata, MsvcMetadataRecovery, MsvcRecoveryError};
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::BoundDeclarations;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

#[derive(Debug)]
pub(super) struct DeclarationMetadata {
    pub enabled: Arc<AtomicBool>,
    pub calls: AtomicUsize,
    pub fail_on: usize,
    pub panic: bool,
    pub clock: Arc<ManualClock>,
}

impl MsvcMetadata for DeclarationMetadata {
    fn resource_declarations(&self) -> BoundDeclarations {
        if self.enabled.load(Ordering::SeqCst)
            && self.calls.fetch_add(1, Ordering::SeqCst) >= self.fail_on
        {
            assert!(!self.panic, "metadata declaration panic fixture");
            self.clock.advance(Duration::from_millis(4));
        }
        precision_msvc_pelite::PeliteMsvcMetadata.resource_declarations()
    }

    fn reproducibility(&self) -> precision_reproducibility::ProviderReproducibility {
        precision_reproducibility::ProviderReproducibility::Attested(
            super::super::support::descriptor("declaration-metadata-fixture"),
        )
    }

    fn recover_exception(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        address: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<precision_cpp::ExceptionFunction>, MsvcRecoveryError> {
        precision_msvc_pelite::PeliteMsvcMetadata.recover_exception(image, bytes, address, budget)
    }

    fn recover(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        budget: &mut PassBudget<'_>,
    ) -> Result<MsvcMetadataRecovery, PassStop> {
        precision_msvc_pelite::PeliteMsvcMetadata.recover(image, bytes, budget)
    }
}
