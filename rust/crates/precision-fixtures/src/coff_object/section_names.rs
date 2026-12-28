use object::pe::IMAGE_SIZEOF_SHORT_NAME;

use super::constants::STRING_TABLE_LENGTH_BYTES;
use super::{FixtureSection, FixtureSectionName};

/// Encodes the section name fields and the string table that holds the long names.
///
/// The returned string table starts with its own length; each field is one section header name.
pub(super) fn encode_names(
    sections: &[FixtureSection],
) -> (Vec<u8>, Vec<[u8; IMAGE_SIZEOF_SHORT_NAME]>) {
    let mut strings = Vec::new();
    let mut fields = Vec::with_capacity(sections.len());
    for section in sections {
        let field = match &section.name {
            FixtureSectionName::Inline(name) => *name,
            FixtureSectionName::StringTable(text) => {
                let offset = STRING_TABLE_LENGTH_BYTES + strings.len();
                strings.extend_from_slice(text.as_bytes());
                strings.push(0);
                reference_field(offset)
            }
        };
        fields.push(field);
    }
    let length = u32::try_from(STRING_TABLE_LENGTH_BYTES + strings.len()).unwrap_or(u32::MAX);
    let mut table = length.to_le_bytes().to_vec();
    table.extend_from_slice(&strings);
    (table, fields)
}

/// The header name field `/offset`, with the decimal offset padded by zeros.
fn reference_field(offset: usize) -> [u8; IMAGE_SIZEOF_SHORT_NAME] {
    let mut field = [0_u8; IMAGE_SIZEOF_SHORT_NAME];
    for (slot, byte) in field.iter_mut().zip(format!("/{offset}").bytes()) {
        *slot = byte;
    }
    field
}
