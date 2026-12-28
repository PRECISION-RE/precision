use precision_binary_model::VirtualAddress;
use precision_decoder::{
    DecodeError, DecodedInstruction, Decoder, FunctionPrologue, TypedInstruction,
};
use precision_reproducibility::ProviderReproducibility;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Actual decoder delegation with scoped observations before full or typed calls.
#[derive(bon::Builder)]
pub struct ObservedDecoder<D> {
    /// Unchanged semantic implementation and provider declaration.
    pub inner: D,
    /// Full and typed decoding call ordinals, excluding prologue probes.
    pub calls: Arc<AtomicUsize>,
    /// Zero-based observation immediately before the actual operation.
    pub before_decode: Arc<dyn Fn(usize) + Send + Sync>,
}

impl<D: std::fmt::Debug> std::fmt::Debug for ObservedDecoder<D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ObservedDecoder")
            .field("inner", &self.inner)
            .field("calls", &self.calls)
            .finish_non_exhaustive()
    }
}

impl<D> ObservedDecoder<D> {
    fn observe(&self) {
        (self.before_decode)(self.calls.fetch_add(1, Ordering::SeqCst));
    }
}

impl<D: Decoder> Decoder for ObservedDecoder<D> {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        self.inner.reproducibility()
    }
    fn probe_function_prologue(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Option<FunctionPrologue> {
        self.inner.probe_function_prologue(bytes, address)
    }
    fn decode_typed(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<TypedInstruction, DecodeError> {
        self.observe();
        self.inner.decode_typed(bytes, address)
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        self.observe();
        self.inner.decode(bytes, address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_reproducibility::ArtifactIdentity;
    use std::sync::Mutex;

    #[test]
    fn observation_preserves_every_actual_decoder_entrance() {
        let inner =
            IcedDecoder::attested(ArtifactIdentity::new("transparent-decoder-test").unwrap())
                .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&seen);
        let decoder = ObservedDecoder::builder()
            .inner(inner.clone())
            .calls(Arc::clone(&calls))
            .before_decode(Arc::new(move |ordinal| {
                observed.lock().unwrap().push(ordinal);
            }))
            .build();
        assert_eq!(decoder.name(), inner.name());
        assert_eq!(decoder.reproducibility(), inner.reproducibility());
        let address = VirtualAddress::new(0x1000);
        let prologue = [0x55, 0x8b, 0xec];
        assert!(inner.probe_function_prologue(&prologue, address).is_some());
        assert_eq!(
            decoder.probe_function_prologue(&prologue, address),
            inner.probe_function_prologue(&prologue, address)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        for bytes in [&[0x90][..], &[0xc3][..], &[][..], &[0xe8][..]] {
            assert_eq!(decoder.decode(bytes, address), inner.decode(bytes, address));
            assert_eq!(
                decoder.decode_typed(bytes, address),
                inner.decode_typed(bytes, address)
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 8);
        assert_eq!(*seen.lock().unwrap(), (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn typed_observation_never_requests_full_presentation() {
        #[derive(Debug)]
        struct TypedOnly;
        impl Decoder for TypedOnly {
            fn name(&self) -> &'static str {
                "typed-only-test"
            }
            fn decode_typed(
                &self,
                bytes: &[u8],
                address: VirtualAddress,
            ) -> Result<TypedInstruction, DecodeError> {
                IcedDecoder.decode_typed(bytes, address)
            }
            fn decode(
                &self,
                _bytes: &[u8],
                _address: VirtualAddress,
            ) -> Result<DecodedInstruction, DecodeError> {
                panic!("typed observation must not request full presentation")
            }
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = ObservedDecoder::builder()
            .inner(TypedOnly)
            .calls(Arc::clone(&calls))
            .before_decode(Arc::new(|_| {}))
            .build();
        let address = VirtualAddress::new(0x1000);
        assert_eq!(
            observed.decode_typed(&[0xc3], address),
            IcedDecoder.decode_typed(&[0xc3], address)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
