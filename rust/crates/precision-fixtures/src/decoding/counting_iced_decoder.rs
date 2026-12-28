use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_reproducibility::ProviderReproducibility;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Counted iced-x86 decoding with an explicit test-provider identity.
#[derive(Debug, bon::Builder)]
pub struct CountingIcedDecoder {
    /// Completed or refused full decoding calls, including default typed decoding.
    pub calls: Arc<AtomicUsize>,
    /// Actual compiled test composition's provider declaration.
    pub reproducibility: ProviderReproducibility,
}

impl Decoder for CountingIcedDecoder {
    fn name(&self) -> &str {
        IcedDecoder.name()
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        self.reproducibility.clone()
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        IcedDecoder.decode(bytes, address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_iced_preserves_full_and_default_typed_decoding() {
        let calls = Arc::new(AtomicUsize::new(0));
        let decoder = CountingIcedDecoder::builder()
            .calls(Arc::clone(&calls))
            .reproducibility(ProviderReproducibility::Uncached(
                precision_reproducibility::UncachedReason::MutableConfiguration,
            ))
            .build();
        let address = VirtualAddress::new(0x1000);
        assert_eq!(decoder.name(), IcedDecoder.name());
        assert!(matches!(
            decoder.reproducibility(),
            ProviderReproducibility::Uncached(
                precision_reproducibility::UncachedReason::MutableConfiguration
            )
        ));
        assert_eq!(
            decoder.decode(&[0x90], address).unwrap(),
            IcedDecoder.decode(&[0x90], address).unwrap()
        );
        assert_eq!(
            decoder.decode_typed(&[0xc3], address).unwrap(),
            IcedDecoder.decode(&[0xc3], address).unwrap().into_typed()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(
            decoder.probe_function_prologue(&[0x55, 0x8b, 0xec], address),
            None
        );
    }
}
