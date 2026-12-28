use crate::IcedDecoder;
use precision_decoder::Decoder;
use precision_reproducibility::{
    ArtifactIdentity, DescriptorError, ProviderDescriptor, ProviderReproducibility,
};

/// Immutable compiled provider with its complete owner-attested implementation identity.
#[derive(Debug, Clone)]
pub struct AttestedIcedDecoder {
    descriptor: ProviderDescriptor,
}

impl IcedDecoder {
    /// Constructs an immutable provider attested by the actual compiled composition.
    ///
    /// The artifact must cover this implementation and every semantic dependency.
    ///
    /// # Errors
    ///
    /// Refused descriptor text or configuration encoding.
    pub fn attested(artifact: ArtifactIdentity) -> Result<AttestedIcedDecoder, DescriptorError> {
        Self::attested_declaring(artifact, None)
    }

    /// Constructs the provider attested by the compiled composition, declaring `semantics_version` when given.
    ///
    /// # Errors
    ///
    /// Refused descriptor text or configuration encoding.
    pub fn attested_declaring(
        artifact: ArtifactIdentity,
        semantics_version: Option<&str>,
    ) -> Result<AttestedIcedDecoder, DescriptorError> {
        let configuration = &[
            ("bitness", crate::constants::PROTECTED_MODE_BITNESS),
            ("options", iced_x86::DecoderOptions::NONE),
        ];
        let descriptor = match semantics_version {
            Some(semantics) => ProviderDescriptor::compiled_with_semantics(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                semantics,
                artifact,
                configuration,
            )?,
            None => ProviderDescriptor::compiled(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                artifact,
                configuration,
            )?,
        };
        Ok(AttestedIcedDecoder { descriptor })
    }
}

impl Decoder for AttestedIcedDecoder {
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(self.descriptor.clone())
    }
    fn name(&self) -> &str {
        IcedDecoder.name()
    }
    fn probe_function_prologue(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Option<precision_decoder::FunctionPrologue> {
        IcedDecoder.probe_function_prologue(bytes, address)
    }
    fn decode_typed(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<precision_decoder::TypedInstruction, precision_decoder::DecodeError> {
        IcedDecoder.decode_typed(bytes, address)
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<precision_decoder::DecodedInstruction, precision_decoder::DecodeError> {
        IcedDecoder.decode(bytes, address)
    }
}
