use precision_binary_model::VirtualAddress;
use precision_decoder::{Decoder, InstructionLength, TypedInstruction, X86Register32};
use precision_loader::LoadedImage;

use super::constants::{BREAKPOINT_FILLER, MAX_SKIPPED_FILLER, NO_OPERATION_FILLER};

/// Recognizes what linkers, compilers and assemblers put between functions to align them.
///
/// Linkers write breakpoints.
/// Compilers and assemblers write instructions without an effect, as long as the room allows.
#[derive(Debug, Clone, Copy)]
pub(in crate::recovery) struct Filler<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    decoder: &'a dyn Decoder,
}

impl<'a> Filler<'a> {
    pub(in crate::recovery) const fn new(
        image: &'a LoadedImage,
        bytes: &'a [u8],
        decoder: &'a dyn Decoder,
    ) -> Self {
        Self {
            image,
            bytes,
            decoder,
        }
    }

    /// Bytes of the filler that starts at `address`: one breakpoint or one instruction.
    pub(in crate::recovery) fn length_at(&self, address: VirtualAddress) -> Option<usize> {
        let bytes = self.image.executable_bytes_at(self.bytes, address)?;
        if is_filler_byte(*bytes.first()?) {
            return Some(1);
        }
        let longest = usize::from(InstructionLength::longest().get()).min(bytes.len());
        let instruction = self
            .decoder
            .decode_typed(bytes.get(..longest)?, address)
            .ok()?;
        let length = usize::from(instruction.length().get());
        (length <= longest && is_alignment(&instruction)).then_some(length)
    }

    /// Whether filler ends just before `address`, where `preceding` are the bytes of the section up to there.
    pub(super) fn ends_before(&self, address: VirtualAddress, preceding: &[u8]) -> bool {
        let Some(last) = preceding.last() else {
            return false;
        };
        let longest = usize::from(InstructionLength::longest().get()).min(preceding.len());
        is_filler_byte(*last)
            || (2..=longest).any(|length| {
                let start = VirtualAddress::new(address.get().saturating_sub(length as u64));
                self.length_at(start) == Some(length)
            })
    }

    /// Whether filler alone lies between the two addresses, which are close to each other.
    pub(super) fn fills(&self, start: VirtualAddress, end: VirtualAddress) -> bool {
        let is_close = end
            .get()
            .checked_sub(start.get())
            .is_some_and(|length| length <= MAX_SKIPPED_FILLER);
        let mut next = start;
        while is_close && next < end {
            let Some(length) = self.length_at(next) else {
                return false;
            };
            next = VirtualAddress::new(next.get().saturating_add(length as u64));
        }
        next == end
    }
}

/// Whether the instruction only aligns what follows.
///
/// `mov edi, edi` is no such evidence: a compiler opens functions with it to leave room for a jump.
pub(super) fn is_alignment(instruction: &TypedInstruction) -> bool {
    instruction.no_operation() == Some(true)
        && instruction
            .register_copy()
            .is_none_or(|copy| copy.destination != X86Register32::Edi)
}

const fn is_filler_byte(byte: u8) -> bool {
    matches!(byte, BREAKPOINT_FILLER | NO_OPERATION_FILLER)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "synthetic fixture assertions")]
mod tests {
    use precision_binary_model::VirtualAddress;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, code_and_data_image};
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::ResourceBounds;

    use super::Filler;

    #[test]
    fn each_form_an_assembler_writes_is_filler_from_its_start_to_its_end() {
        for (code, expected) in [
            // int3; nop
            (&[0xcc][..], true),
            (&[0x90], true),
            // xchg ax, ax; mov esi, esi; lea esi, [esi + 0]
            (&[0x66, 0x90], true),
            (&[0x89, 0xf6], true),
            (&[0x8d, 0x76, 0x00], true),
            // lea esi, [esi + 0], with an index byte and with a long displacement
            (&[0x8d, 0x74, 0x26, 0x00], true),
            (&[0x8d, 0xb6, 0, 0, 0, 0], true),
            (&[0x8d, 0xb4, 0x26, 0, 0, 0, 0], true),
            // cs lea esi, [esi + 0]; nop word cs:[eax + eax + 0]
            (&[0x2e, 0x8d, 0xb4, 0x26, 0, 0, 0, 0], true),
            (&[0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0], true),
            // mov edi, edi, with which functions start
            (&[0x8b, 0xff], false),
            // lea esi, [esi + 1]; ret; add [eax], al
            (&[0x8d, 0x76, 0x01], false),
            (&[0xc3], false),
            (&[0x00, 0x00], false),
        ] {
            let mut text = code.to_vec();
            text.resize(0x20, 0xc3);
            let bytes = code_and_data_image(&text, &[]);
            let image = ObjectLoader
                .load(&bytes, &ResourceBounds::default())
                .unwrap();
            let filler = Filler::new(&image, &bytes, &IcedDecoder);
            let start = VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS);
            let end = VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + code.len() as u64);
            assert_eq!(filler.length_at(start).is_some(), expected, "{code:02x?}");
            assert_eq!(filler.ends_before(end, code), expected, "{code:02x?}");
            assert_eq!(filler.fills(start, end), expected, "{code:02x?}");
        }
    }
}
