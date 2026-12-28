use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};

use super::error::SweepError;
use super::sweep_entry::SweepEntry;

/// The linear sweep of a run of bytes, front to back, as an iterator of entries.
///
/// At each position the decoder reads the instruction that starts there. A position at which it reads none is an
/// invalid byte, and the sweep goes on one byte further. An instruction that claims more bytes than remain is also
/// an invalid byte, since no decoder may read past the bytes it is given.
#[derive(Debug, Clone)]
pub struct LinearSweep<'a> {
    decoder: &'a dyn Decoder,
    bytes: &'a [u8],
    start: VirtualAddress,
    offset: usize,
}

#[bon::bon]
impl<'a> LinearSweep<'a> {
    /// The sweep of `bytes`, the first of which sits at `start`, through `decoder`.
    ///
    /// # Errors
    ///
    /// [`SweepError::RangeOverflowsAddressSpace`] when the addresses of the bytes pass the 64-bit space.
    #[builder]
    pub fn new(
        decoder: &'a dyn Decoder,
        bytes: &'a [u8],
        start: VirtualAddress,
    ) -> Result<Self, SweepError> {
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if start.get().checked_add(length).is_none() {
            return Err(SweepError::RangeOverflowsAddressSpace {
                start: start.get(),
                length,
            });
        }
        Ok(Self {
            decoder,
            bytes,
            start,
            offset: 0,
        })
    }

    /// Address of the byte at `offset` from the start, which the constructor checked cannot overflow.
    fn address_at(&self, offset: usize) -> VirtualAddress {
        let offset = u64::try_from(offset).unwrap_or(u64::MAX);
        VirtualAddress::new(self.start.get().saturating_add(offset))
    }
}

impl Iterator for LinearSweep<'_> {
    type Item = SweepEntry;

    fn next(&mut self) -> Option<SweepEntry> {
        let remaining = self
            .bytes
            .get(self.offset..)
            .filter(|rest| !rest.is_empty())?;
        let address = self.address_at(self.offset);
        let first = remaining.first().copied()?;
        let entry = match decode_within(self.decoder, remaining, address) {
            Ok(instruction) => SweepEntry::Instruction {
                address,
                instruction: Box::new(instruction),
            },
            Err(error) => SweepEntry::Invalid {
                address,
                byte: first,
                error,
            },
        };
        self.offset += usize::from(entry.length());
        Some(entry)
    }
}

/// The instruction `decoder` reads at the start of `bytes`, which must fit within them.
///
/// An instruction that claims more bytes than `bytes` holds is reported as truncated, since no decoder may read
/// past the bytes it is given.
pub(crate) fn decode_within(
    decoder: &dyn Decoder,
    bytes: &[u8],
    address: VirtualAddress,
) -> Result<DecodedInstruction, DecodeError> {
    let instruction = decoder.decode(bytes, address)?;
    if usize::from(instruction.length().get()) > bytes.len() {
        return Err(DecodeError::Truncated);
    }
    Ok(instruction)
}
