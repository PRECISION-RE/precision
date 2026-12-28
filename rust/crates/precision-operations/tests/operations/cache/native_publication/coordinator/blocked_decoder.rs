use super::super::super::support::descriptor;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_reproducibility::ProviderReproducibility;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Debug, bon::Builder)]
pub(super) struct BlockedDecoder {
    pub entered: mpsc::Sender<()>,
    pub released: Mutex<mpsc::Receiver<()>>,
    pub blocked: AtomicBool,
}

impl Decoder for BlockedDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(descriptor("trusted-complete-test-decoder-blocked"))
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        if !self.blocked.swap(true, Ordering::SeqCst) {
            self.entered.send(()).unwrap();
            self.released
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        }
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}
