use precision_binary_model::VirtualAddress;

use super::decoder_verdict::DecoderVerdict;
use crate::explanation::{ExplanationClass, explain};

/// A position at which two decoders differ on the length or the mnemonic of the instruction.
///
/// The record holds the bytes the decoders read and, when a rule explains the difference, the class of its
/// explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disagreement {
    address: VirtualAddress,
    bytes: Vec<u8>,
    primary: DecoderVerdict,
    secondary: DecoderVerdict,
    explanation: Option<ExplanationClass>,
}

#[bon::bon]
impl Disagreement {
    /// The disagreement of `primary` and `secondary` over `bytes` at `address`, with its explanation if a rule
    /// gives one.
    #[must_use]
    #[builder]
    pub fn new(
        address: VirtualAddress,
        bytes: Vec<u8>,
        primary: DecoderVerdict,
        secondary: DecoderVerdict,
    ) -> Self {
        let explanation = explain(&bytes, &primary, &secondary);
        Self {
            address,
            bytes,
            primary,
            secondary,
            explanation,
        }
    }

    /// Address of the first byte.
    #[must_use]
    pub const fn address(&self) -> VirtualAddress {
        self.address
    }

    /// The bytes of the longest instruction either decoder read, or the first byte when neither read one.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// What the primary decoder made of the bytes.
    #[must_use]
    pub const fn primary(&self) -> &DecoderVerdict {
        &self.primary
    }

    /// What the secondary decoder made of the bytes.
    #[must_use]
    pub const fn secondary(&self) -> &DecoderVerdict {
        &self.secondary
    }

    /// The class of the explanation, `None` when no rule explains the difference.
    #[must_use]
    pub const fn explanation(&self) -> Option<ExplanationClass> {
        self.explanation
    }
}
