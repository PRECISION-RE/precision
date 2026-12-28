use std::collections::BTreeMap;

use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{AddressOperandKind, DecodedInstruction};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::discovery::{
    instruction_coverage, metadata_coverage::MetadataCoverage, routines::SwitchData,
};
use super::written_language::{is_kana, is_mostly_its_own_letters, is_written_language};
use crate::{DataReference, StringEncoding};

/// Bytes of one stored 32-bit address, which is also its alignment.
const ADDRESS_BYTES: usize = size_of::<u32>();

/// Decides whether terminated characters at a referenced address are a text of the program.
///
/// Any bytes read as characters, and numbers, addresses and code are referenced like texts are.
#[derive(Debug, Clone, Copy, Builder)]
pub(in crate::recovery) struct TextEvidence<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    switch_data: &'a SwitchData,
    metadata: &'a MetadataCoverage,
}

impl TextEvidence<'_> {
    /// Whether the recovery already gives the bytes at `address` another meaning.
    ///
    /// That is an instruction, a table of an indexed jump or a record of the import directory.
    pub(super) fn is_claimed(&self, address: VirtualAddress) -> bool {
        self.instructions.contains_key(&address)
            || instruction_coverage::contains_interior(self.instructions, address)
            || self.switch_data.covers(address)
            || self.metadata.contains(address)
    }

    /// Whether `text`, read at `address`, can be a text in that encoding.
    ///
    /// Single-byte characters are printable already, which few numbers are over more than one word.
    /// One word that code only reads needs letters and digits: the bytes of a number are often printable.
    /// Two-byte characters cover nearly every value, so they need an even address and one written language.
    /// Beyond ASCII, an instruction also states their address, where numbers are read by their value.
    /// A text that code copies word by word starts on a word, and most of its characters are letters of its own.
    /// They are refused where each aligned word is an address of the image.
    /// They are refused too where the same bytes are short single-byte texts, one after the other.
    pub(super) fn supports(
        &self,
        address: VirtualAddress,
        encoding: StringEncoding,
        text: &str,
        references: &[DataReference],
    ) -> bool {
        match encoding {
            StringEncoding::Ascii => {
                text.len() > ADDRESS_BYTES
                    || is_stated(references)
                    || text.bytes().all(|byte| byte.is_ascii_alphanumeric())
            }
            StringEncoding::Utf16Le => {
                address.get().is_multiple_of(size_of::<u16>() as u64)
                    && (text.is_ascii()
                        || (is_stated(references)
                            || address.get().is_multiple_of(ADDRESS_BYTES as u64)
                                && is_mostly_its_own_letters(text))
                            && is_written_language(text)
                            && !self.holds_addresses(address, text)
                            && (is_kana(text) || !holds_single_byte_texts(text)))
            }
        }
    }

    /// First address of the run of characters that `address` is part of.
    ///
    /// Fewer characters than the `minimum` of a text are none: an address or a number can end in printable bytes.
    /// They are part of it all the same where they start a word and `address` does not, as compilers place texts.
    pub(super) fn run_start(
        &self,
        address: VirtualAddress,
        encoding: StringEncoding,
        minimum: u32,
        budget: &PassBudget<'_>,
    ) -> Result<VirtualAddress, PassStop> {
        let width = match encoding {
            StringEncoding::Ascii => 1,
            StringEncoding::Utf16Le => size_of::<u16>(),
        };
        let (mut start, mut count) = (address, 0_u32);
        while let Some(previous) = self.character_before(start, width) {
            budget.checkpoint()?;
            start = previous;
            count = count.saturating_add(1);
        }
        let is_aligned =
            |address: VirtualAddress| address.get().is_multiple_of(ADDRESS_BYTES as u64);
        let starts_a_word = is_aligned(start) && !is_aligned(address);
        Ok(if count < minimum && !starts_a_word {
            address
        } else {
            start
        })
    }

    /// Address of the printable character of `width` bytes that ends at `end`.
    fn character_before(&self, end: VirtualAddress, width: usize) -> Option<VirtualAddress> {
        let start = VirtualAddress::new(end.get().checked_sub(width as u64)?);
        let [character, rest @ ..] = self
            .image
            .mapped_bytes_at(self.bytes, start)?
            .get(..width)?
        else {
            return None;
        };
        (is_printable(*character) && rest.iter().all(|byte| *byte == 0)).then_some(start)
    }

    fn holds_addresses(&self, address: VirtualAddress, text: &str) -> bool {
        let length = text.encode_utf16().count() * size_of::<u16>();
        if !address.get().is_multiple_of(ADDRESS_BYTES as u64) || length < ADDRESS_BYTES {
            return false;
        }
        self.image
            .mapped_bytes_at(self.bytes, address)
            .and_then(|bytes| bytes.get(..length))
            .is_some_and(|bytes| {
                bytes.as_chunks::<ADDRESS_BYTES>().0.iter().all(|encoded| {
                    let value = VirtualAddress::new(u64::from(u32::from_le_bytes(*encoded)));
                    self.image.sections().iter().any(|section| {
                        let range = section.runtime_range();
                        (range.start().get()..range.end_exclusive()).contains(&value.get())
                    })
                })
            })
    }
}

/// Whether an instruction states the address itself, and does not only read what lies there.
pub(super) fn is_stated(references: &[DataReference]) -> bool {
    references
        .iter()
        .any(|reference| reference.kind == AddressOperandKind::Immediate)
}

/// Whether the bytes of the two-byte `text` are all printable single-byte characters and ends of texts.
fn holds_single_byte_texts(text: &str) -> bool {
    let is_character_or_end = |byte: u8| byte == 0 || is_printable(byte);
    text.encode_utf16()
        .flat_map(u16::to_le_bytes)
        .all(is_character_or_end)
}

/// Printable seven-bit character, or a line or column separator.
const fn is_printable(byte: u8) -> bool {
    byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}
