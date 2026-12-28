use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_loader::{LoadedImage, RelocationKind, Section};
use precision_pass_host::{PassBudget, PassStop};

use super::constants::{
    ADDRESS_BYTES, OUTERMOST_SCOPE_LEVELS, TEXT_RUN_BYTES, WIDE_TEXT_RUN_CHARACTERS,
};

/// Slots of the data sections by the executable address each one holds.
///
/// A slot is aligned on its own size and its section is not executable.
/// When the image states its relocations, a slot without one holds no address.
/// Without relocations, a slot that reads as text is left out. The slots of an exception scope always are.
pub(super) fn collect(
    image: &LoadedImage,
    bytes: &[u8],
    budget: &mut PassBudget<'_>,
) -> Result<BTreeMap<VirtualAddress, Vec<VirtualAddress>>, PassStop> {
    let relocated = relocated_fields(image, budget)?;
    let mut slots = BTreeMap::<VirtualAddress, Vec<VirtualAddress>>::new();
    for section in image.sections() {
        if section.permissions().executable() {
            continue;
        }
        let content = SectionContent {
            section,
            bytes: image.section_bytes(bytes, section),
        };
        for offset in (0..content.bytes.len()).step_by(ADDRESS_BYTES) {
            budget.checkpoint()?;
            let Some(target) = content
                .word(offset)
                .map(|value| VirtualAddress::new(u64::from(value)))
            else {
                continue;
            };
            if image.executable_bytes_at(bytes, target).is_none() {
                continue;
            }
            let slot = VirtualAddress::new(section.runtime_range().start().get() + offset as u64);
            let is_address = !content.reads_as_scope(offset)
                && match &relocated {
                    Some(relocated) => relocated.contains(&slot),
                    None => !content.reads_as_text(offset),
                };
            if is_address {
                budget.charge::<(VirtualAddress, VirtualAddress)>(0)?;
                slots.entry(target).or_default().push(slot);
            }
        }
    }
    Ok(slots)
}

/// Addresses of the 32-bit fields the loader adjusts, or nothing for an image that states no relocation.
pub(super) fn relocated_fields(
    image: &LoadedImage,
    budget: &mut PassBudget<'_>,
) -> Result<Option<BTreeSet<VirtualAddress>>, PassStop> {
    if image.relocations().is_empty() {
        return Ok(None);
    }
    let mut fields = BTreeSet::new();
    for relocation in image.relocations() {
        if relocation.kind() == RelocationKind::HighLow {
            budget.charge::<VirtualAddress>(0)?;
            fields.insert(relocation.address());
        }
    }
    Ok(Some(fields))
}

/// File bytes of one data section.
#[derive(Debug, Clone, Copy)]
struct SectionContent<'a> {
    section: &'a Section,
    bytes: &'a [u8],
}

impl SectionContent<'_> {
    fn word(&self, offset: usize) -> Option<u32> {
        self.bytes
            .get(offset..)?
            .first_chunk()
            .map(|encoded| u32::from_le_bytes(*encoded))
    }

    /// Whether the word at `offset` lies in a run of single-byte or of two-byte text.
    fn reads_as_text(&self, offset: usize) -> bool {
        let is_wide_character = |unit: usize| {
            self.bytes.get(unit * 2).copied().is_some_and(is_printable)
                && self.bytes.get(unit * 2 + 1) == Some(&0)
        };
        let is_character =
            |position: usize| self.bytes.get(position).copied().is_some_and(is_printable);
        let word_units = [offset / 2, offset / 2 + 1];
        // The top byte of an address is zero below 16 MiB, so the last byte of the word may end the text.
        let word_bytes = [offset, offset + 1, offset + 2];
        word_units.into_iter().all(is_wide_character)
            && run_length(word_units, is_wide_character) >= WIDE_TEXT_RUN_CHARACTERS
            || word_bytes.into_iter().all(is_character)
                && run_length(word_bytes, is_character) >= TEXT_RUN_BYTES
    }

    /// Whether the word at `offset` is the filter or the handler of an outermost exception scope.
    ///
    /// A scope is an enclosing level, a filter and a handler, in constant data.
    /// Its code runs in the frame of its function, so it opens none.
    fn reads_as_scope(&self, offset: usize) -> bool {
        !self.section.permissions().writable()
            && [ADDRESS_BYTES, 2 * ADDRESS_BYTES]
                .into_iter()
                .filter_map(|distance| self.word(offset.checked_sub(distance)?))
                .any(|level| OUTERMOST_SCOPE_LEVELS.contains(&level))
    }
}

/// Length of the run that holds `positions`, bounded by what the two text rules need.
fn run_length<const COUNT: usize>(
    positions: [usize; COUNT],
    belongs: impl Fn(usize) -> bool,
) -> usize {
    let (Some(first), Some(last)) = (positions.first(), positions.last()) else {
        return 0;
    };
    let before = (1..=TEXT_RUN_BYTES)
        .take_while(|distance| first.checked_sub(*distance).is_some_and(&belongs))
        .count();
    let after = (1..=TEXT_RUN_BYTES)
        .take_while(|distance| belongs(last + distance))
        .count();
    before + COUNT + after
}

const fn is_printable(byte: u8) -> bool {
    byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "unit test assertions")]
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::ResourceBounds;

    use super::SectionContent;

    /// Whether the word after `before` reads as text when `after` follows it.
    fn reads_as_text(before: &[u8], word: [u8; 4], after: &[u8]) -> bool {
        let image = precision_fixtures::small_image();
        let image = ObjectLoader
            .load(&image, &ResourceBounds::default())
            .unwrap();
        SectionContent {
            section: image.sections().first().unwrap(),
            bytes: &[before, &word, after].concat(),
        }
        .reads_as_text(before.len())
    }

    #[test]
    fn a_word_inside_text_is_no_address() {
        assert!(reads_as_text(b"KERNEL32", *b".dl\0", &[]));
        assert!(reads_as_text(b"a\0b\0", *b"P\0B\0", b"\0\0"));
        assert!(reads_as_text(&[], *b"P\0B\0", b"c\0d\0"));
    }

    #[test]
    fn an_address_whose_bytes_are_printable_stays_an_address() {
        // 0x00446170 among other addresses, then after a floating-point value.
        let word = [0x70, 0x61, 0x44, 0];
        assert!(!reads_as_text(&[0x10, 0x20, 0x44, 0], word, &[0; 4]));
        assert!(!reads_as_text(&[0, 0, 0x48, 0x42], word, &[0; 4]));
        assert!(!reads_as_text(&[0; 4], *b"P\0B\0", &[0; 4]));
    }
}
