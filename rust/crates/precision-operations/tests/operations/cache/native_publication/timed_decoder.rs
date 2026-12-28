use precision_binary_model::VirtualAddress;
use precision_clock::ManualClock;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_reproducibility::ProviderReproducibility;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Unchanged decoded semantics with test-controlled qualification latency.
#[derive(Debug, bon::Builder)]
pub(super) struct TimedDecoder {
    pub(super) delayed: Arc<AtomicBool>,
    pub(super) delay: Duration,
    #[builder(default)]
    pub(super) attestation_delay: Duration,
    pub(super) clock: Arc<ManualClock>,
}

impl Decoder for TimedDecoder {
    fn name(&self) -> &'static str {
        "timed-native-fixture"
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        if self.delayed.load(Ordering::SeqCst) {
            self.clock.advance(self.attestation_delay);
        }
        ProviderReproducibility::Attested(super::super::support::descriptor(
            "trusted-timed-native-fixture",
        ))
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        if self.delayed.load(Ordering::SeqCst) {
            self.clock.advance(self.delay);
        }
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}
