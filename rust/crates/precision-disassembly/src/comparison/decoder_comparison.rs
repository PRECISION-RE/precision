use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;

use super::decoder_verdict::DecoderVerdict;
use super::disagreement::Disagreement;
use crate::sweep::{LinearSweep, SweepEntry, SweepError, decode_within};

/// The comparison of two decoders along the linear sweep of the first.
///
/// The primary decoder sweeps the bytes. At each position where one of its entries starts, the secondary decoder
/// reads the instruction that starts there, and the two verdicts are compared on length and mnemonic. The secondary
/// decoder is never carried along by its own lengths: it restarts at the primary's next entry, so one difference
/// never shifts every position after it.
#[derive(Debug, Clone)]
pub struct DecoderComparison<'a> {
    secondary: &'a dyn Decoder,
    bytes: &'a [u8],
    start: VirtualAddress,
    sweep: LinearSweep<'a>,
}

/// One position of the comparison: where it is and, if the decoders differ there, how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparedPosition {
    address: VirtualAddress,
    disagreement: Option<Disagreement>,
}

impl ComparedPosition {
    /// Address of the first byte of the position.
    #[must_use]
    pub const fn address(&self) -> VirtualAddress {
        self.address
    }

    /// How the decoders differ here, `None` when they agree.
    #[must_use]
    pub const fn disagreement(&self) -> Option<&Disagreement> {
        self.disagreement.as_ref()
    }

    /// How the decoders differ here, by value.
    #[must_use]
    pub fn into_disagreement(self) -> Option<Disagreement> {
        self.disagreement
    }
}

#[bon::bon]
impl<'a> DecoderComparison<'a> {
    /// The comparison of `primary` and `secondary` over `bytes`, the first of which sits at `start`.
    ///
    /// # Errors
    ///
    /// [`SweepError::RangeOverflowsAddressSpace`] when the addresses of the bytes pass the 64-bit space.
    #[builder]
    pub fn new(
        primary: &'a dyn Decoder,
        secondary: &'a dyn Decoder,
        bytes: &'a [u8],
        start: VirtualAddress,
    ) -> Result<Self, SweepError> {
        Ok(Self {
            secondary,
            bytes,
            start,
            sweep: LinearSweep::builder()
                .decoder(primary)
                .bytes(bytes)
                .start(start)
                .build()?,
        })
    }
}

impl Iterator for DecoderComparison<'_> {
    type Item = ComparedPosition;

    fn next(&mut self) -> Option<ComparedPosition> {
        let entry = self.sweep.next()?;
        let address = entry.address();
        let offset = usize::try_from(address.get() - self.start.get()).unwrap_or(usize::MAX);
        let remaining = self.bytes.get(offset..).unwrap_or_default();

        let (primary, primary_length) = match &entry {
            SweepEntry::Instruction { instruction, .. } => (
                DecoderVerdict::of(Ok(instruction)),
                instruction.length().get(),
            ),
            SweepEntry::Invalid { error, .. } => (DecoderVerdict::Failed(*error), 1),
        };
        let secondary_result = decode_within(self.secondary, remaining, address);
        let secondary = DecoderVerdict::of(secondary_result.as_ref().map_err(|error| *error));

        let disagreement = if primary.agrees_with(&secondary) {
            None
        } else {
            let covered = secondary
                .length()
                .map_or(primary_length, |length| length.get().max(primary_length));
            let bytes = remaining
                .get(..usize::from(covered))
                .unwrap_or(remaining)
                .to_vec();
            Some(
                Disagreement::builder()
                    .address(address)
                    .bytes(bytes)
                    .primary(primary)
                    .secondary(secondary)
                    .build(),
            )
        };
        Some(ComparedPosition {
            address,
            disagreement,
        })
    }
}
