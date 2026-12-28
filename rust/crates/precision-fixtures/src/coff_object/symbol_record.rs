use object::pe::{
    IMAGE_COMDAT_SELECT_ASSOCIATIVE, IMAGE_SIZEOF_SHORT_NAME, IMAGE_SYM_CLASS_EXTERNAL,
    IMAGE_SYM_CLASS_STATIC,
};

use super::constants::FUNCTION_AUXILIARY_TAIL_BYTES;
use super::{FixtureSection, FixtureSymbol};

/// Appends one primary symbol record, with its auxiliary record when it has one.
pub(super) fn push_symbol(
    bytes: &mut Vec<u8>,
    index: usize,
    symbol: &FixtureSymbol,
    sections: &[FixtureSection],
) {
    let mut inline = [0_u8; IMAGE_SIZEOF_SHORT_NAME];
    for (slot, byte) in inline.iter_mut().zip(format!("s{index}").bytes()) {
        *slot = byte;
    }
    let (section, value) = symbol.place();
    let (symbol_type, auxiliaries) = symbol.typing();
    bytes.extend_from_slice(&inline);
    bytes.extend_from_slice(&value.to_le_bytes());
    bytes.extend_from_slice(&section.to_le_bytes());
    bytes.extend_from_slice(&symbol_type.to_le_bytes());
    let storage_class = match symbol {
        FixtureSymbol::SectionDefinition { .. } | FixtureSymbol::Label { .. } => {
            IMAGE_SYM_CLASS_STATIC.0
        }
        _ => IMAGE_SYM_CLASS_EXTERNAL.0,
    };
    bytes.extend_from_slice(&[storage_class, auxiliaries]);
    match symbol {
        FixtureSymbol::FunctionWithAuxiliary { size, .. } => {
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes.extend_from_slice(&size.to_le_bytes());
            bytes.extend_from_slice(&[0; FUNCTION_AUXILIARY_TAIL_BYTES]);
        }
        FixtureSymbol::SectionDefinition {
            section,
            association,
        } => {
            let length = sections
                .get(
                    usize::try_from(*section)
                        .unwrap_or_default()
                        .saturating_sub(1),
                )
                .map_or(0, |owner| {
                    u32::try_from(owner.bytes.len()).unwrap_or(u32::MAX)
                });
            let selection = if association.is_some() {
                IMAGE_COMDAT_SELECT_ASSOCIATIVE.0
            } else {
                0
            };
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(&0_u16.to_le_bytes());
            bytes.extend_from_slice(&0_u16.to_le_bytes());
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes.extend_from_slice(&association.unwrap_or(0).to_le_bytes());
            bytes.extend_from_slice(&[selection, 0, 0, 0]);
        }
        FixtureSymbol::Label { .. }
        | FixtureSymbol::ExternalLabel { .. }
        | FixtureSymbol::FunctionTyped { .. } => {}
    }
}
