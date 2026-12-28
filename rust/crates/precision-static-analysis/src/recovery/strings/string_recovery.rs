use crate::graph::{DataReference, StringCandidate, StringEncoding};
use precision_binary_model::VirtualAddress;
use precision_decoder::DecodedInstruction;
use precision_loader::LoadedImage;
use precision_pass_host::PassBudget;
use precision_pass_host::PassStop;
use std::collections::BTreeMap;

use super::{TextEvidence, text_evidence::is_stated, written_language::is_kana};

type ReferencesByTarget = BTreeMap<VirtualAddress, Vec<DataReference>>;

/// What the address operands of the code reach.
#[derive(Debug)]
pub(in crate::recovery) struct ReferencedData {
    pub(in crate::recovery) references: Vec<DataReference>,
    pub(in crate::recovery) strings: Vec<StringCandidate>,
    /// Addresses whose bytes read as terminated characters that nothing shows to be a text.
    pub(in crate::recovery) refused_strings: u64,
}

/// Recover mapped address evidence and the terminated strings it reaches.
pub(in crate::recovery) fn recover(
    image: &LoadedImage,
    bytes: &[u8],
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    evidence: &TextEvidence<'_>,
    minimum: u32,
    budget: &mut PassBudget<'_>,
) -> Result<ReferencedData, PassStop> {
    let mut by_target = BTreeMap::new();
    for (source, instruction) in instructions {
        for operand in instruction.address_operands() {
            let target = operand.address();
            if image.mapped_bytes_at(bytes, target).is_none() {
                continue;
            }
            budget.charge::<DataReference>(0)?;
            by_target.entry(target).or_insert_with(Vec::new).push(
                DataReference::builder()
                    .source(*source)
                    .target(target)
                    .kind(operand.kind())
                    .build(),
            );
        }
    }
    let (strings, refused_strings) = strings(image, bytes, &by_target, evidence, minimum, budget)?;
    let mut references: Vec<_> = by_target.into_values().flatten().collect();
    references.sort_by_key(|reference| (reference.source, reference.target));
    Ok(ReferencedData {
        references,
        strings,
        refused_strings,
    })
}

/// Texts by address, each in the first encoding its bytes support, and the count of what was refused.
///
/// Bytes that read as a single-byte text are never read as a two-byte one, unless they are all kana.
/// An address inside a longer text is a text of its own when instructions state both addresses.
/// Code that copies a text reads its later parts too, without stating where they lie.
fn strings(
    image: &LoadedImage,
    bytes: &[u8],
    by_target: &ReferencesByTarget,
    evidence: &TextEvidence<'_>,
    minimum: u32,
    budget: &mut PassBudget<'_>,
) -> Result<(Vec<StringCandidate>, u64), PassStop> {
    let mut strings = Vec::new();
    let mut refused = 0_u64;
    for (address, references) in by_target {
        budget.checkpoint()?;
        if evidence.is_claimed(*address) {
            continue;
        }
        let Some(bytes) = image.mapped_bytes_at(bytes, *address) else {
            continue;
        };
        let wide = text(bytes, StringEncoding::Utf16Le, minimum, budget)?;
        let narrow = if wide.as_deref().is_some_and(is_kana) {
            None
        } else {
            text(bytes, StringEncoding::Ascii, minimum, budget)?
        };
        let readings = [
            narrow.map(|text| (StringEncoding::Ascii, text)),
            wide.map(|text| (StringEncoding::Utf16Le, text)),
        ];
        let mut is_refused = false;
        for (encoding, text) in readings.into_iter().flatten() {
            let start = evidence.run_start(*address, encoding, minimum, budget)?;
            let is_whole =
                start == *address || is_stated(references) && by_target.contains_key(&start);
            if is_whole && evidence.supports(*address, encoding, &text, references) {
                budget.charge::<StringCandidate>(
                    text.len()
                        .saturating_add(size_of_val(references.as_slice())),
                )?;
                strings.push(
                    StringCandidate::builder()
                        .address(*address)
                        .encoding(encoding)
                        .text(text)
                        .references(references.clone())
                        .build(),
                );
                is_refused = false;
                break;
            }
            is_refused = true;
        }
        refused = refused.saturating_add(u64::from(is_refused));
    }
    Ok((strings, refused))
}

fn printable(character: char) -> bool {
    !character.is_control() || matches!(character, '\n' | '\r' | '\t')
}

fn text(
    bytes: &[u8],
    encoding: StringEncoding,
    minimum: u32,
    budget: &mut PassBudget<'_>,
) -> Result<Option<String>, PassStop> {
    match encoding {
        StringEncoding::Ascii => {
            for (length, byte) in bytes.iter().enumerate() {
                budget.checkpoint()?;
                if *byte == 0 {
                    if u64::try_from(length).unwrap_or(u64::MAX) < u64::from(minimum) {
                        return Ok(None);
                    }
                    budget.check_payload(length)?;
                    return Ok(std::str::from_utf8(bytes.get(..length).unwrap_or_default())
                        .ok()
                        .map(str::to_owned));
                }
                if !byte.is_ascii() || !printable(char::from(*byte)) {
                    return Ok(None);
                }
            }
            Ok(None)
        }
        StringEncoding::Utf16Le => {
            let mut utf8_bytes = 0_usize;
            for (characters, character) in char::decode_utf16(utf16_units(bytes)).enumerate() {
                budget.checkpoint()?;
                let Ok(character) = character else {
                    return Ok(None);
                };
                if character == '\0' {
                    if u64::try_from(characters).unwrap_or(u64::MAX) < u64::from(minimum) {
                        return Ok(None);
                    }
                    budget.check_payload(utf8_bytes)?;
                    return utf16_text(bytes, utf8_bytes, budget);
                }
                if !printable(character) {
                    return Ok(None);
                }
                utf8_bytes = utf8_bytes.saturating_add(character.len_utf8());
                budget.check_payload(utf8_bytes)?;
            }
            Ok(None)
        }
    }
}

fn utf16_units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes
        .as_chunks::<{ size_of::<u16>() }>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
}

/// Allocates exactly the validated UTF-8 payload, with cooperative cancellation.
fn utf16_text(
    bytes: &[u8],
    utf8_bytes: usize,
    budget: &PassBudget<'_>,
) -> Result<Option<String>, PassStop> {
    let mut text = String::with_capacity(utf8_bytes);
    for character in char::decode_utf16(utf16_units(bytes)) {
        budget.checkpoint()?;
        let Ok(character) = character else {
            return Ok(None);
        };
        if character == '\0' {
            return Ok(Some(text));
        }
        text.push(character);
    }
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit test assertions")]
mod tests {
    use super::{PassBudget, StringEncoding, text};
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn termination_and_minimum_length_are_required() {
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::builder().pass_time_budget_ms(1_000).build(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        assert_eq!(
            text(b"hello\0", StringEncoding::Ascii, 4, &mut budget).unwrap(),
            Some("hello".to_owned())
        );
        assert_eq!(
            text(b"hey\0", StringEncoding::Ascii, 4, &mut budget).unwrap(),
            None
        );
        assert_eq!(
            text(b"hello", StringEncoding::Ascii, 4, &mut budget).unwrap(),
            None
        );
    }

    #[test]
    fn utf16_surrogates_are_validated_and_counted_as_characters() {
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::builder().pass_time_budget_ms(1_000).build(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        let bytes = [0x3d, 0xd8, 0x00, 0xde, 0, 0];
        assert_eq!(
            text(&bytes, StringEncoding::Utf16Le, 1, &mut budget)
                .unwrap()
                .as_deref(),
            Some("😀")
        );
        assert_eq!(
            text(&[0, 0xd8, 0, 0], StringEncoding::Utf16Le, 1, &mut budget).unwrap(),
            None
        );
    }
}
