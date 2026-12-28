use std::fmt::Debug;

use precision_binary_model::VirtualAddress;

use super::DecodeError;
use crate::instruction::DecodedInstruction;

/// Reads the x86 instruction that starts a run of bytes.
pub trait Decoder: Debug + Send + Sync {
    /// Complete immutable semantic attestation; unidentified implementations run uncached.
    fn reproducibility(&self) -> precision_reproducibility::ProviderReproducibility {
        precision_reproducibility::ProviderReproducibility::default()
    }

    /// Name of the decoder, as a report cites it.
    fn name(&self) -> &str;

    /// Complete semantic prologue pattern; absent for unsupported, incomplete or nonmatching bytes.
    ///
    /// Pattern probes request no presentation and never establish a function boundary.
    fn probe_function_prologue(
        &self,
        _bytes: &[u8],
        _address: VirtualAddress,
    ) -> Option<crate::FunctionPrologue> {
        None
    }

    /// Decode extent and recognized semantics without requesting presentation text.
    ///
    /// The default implementation retains the semantic record of a full decoding.
    ///
    /// # Errors
    ///
    /// The same invalid, truncated or empty-input refusal as full decoding.
    fn decode_typed(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<crate::TypedInstruction, DecodeError> {
        self.decode(bytes, address)
            .map(DecodedInstruction::into_typed)
    }

    /// The instruction `bytes` start with, as it would sit at `address`.
    ///
    /// The address decides the target of a relative branch. An implementation never panics, whatever the bytes.
    ///
    /// # Errors
    ///
    /// [`DecodeError`] telling whether there is no byte, the bytes end inside an instruction, or they encode none.
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError>;
}
