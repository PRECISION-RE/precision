use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_reproducibility::ProviderReproducibility;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug)]
pub(super) struct PanickingAttestationDecoder {
    pub(super) panics: Arc<AtomicBool>,
}

impl Decoder for PanickingAttestationDecoder {
    fn name(&self) -> &'static str {
        "panicking-attestation-fixture"
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        assert!(
            !self.panics.load(Ordering::SeqCst),
            "deliberate attestation panic"
        );
        ProviderReproducibility::Attested(super::super::support::descriptor(
            "trusted-panicking-attestation-fixture",
        ))
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}
