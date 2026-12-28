use crate::{DATA_CHARACTERISTICS, SMALL_IMAGE_CODE_FILE_OFFSET, small_image};

/// Address of the first byte of the data section of [`code_and_data_image`].
pub const DATA_ADDRESS: u64 = 0x0040_2000;

/// Unit of the bytes a section holds in the file.
const SECTION_BYTES: usize = 0x200;

/// A PE32 image of one code section and one data section, holding `code` and `data` from their first bytes.
///
/// Breakpoint filler ends the code section, which grows with `code`, and zeros end the data section.
/// The code starts at [`crate::SMALL_IMAGE_TEXT_ADDRESS`] and the data at [`DATA_ADDRESS`].
#[must_use]
pub fn code_and_data_image(code: &[u8], data: &[u8]) -> Vec<u8> {
    let mut bytes = small_image();
    let code_bytes = code.len().max(1).next_multiple_of(SECTION_BYTES);
    let code_start = SMALL_IMAGE_CODE_FILE_OFFSET;
    let data_start = code_start + code_bytes;
    let field = |value: usize| u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes();
    bytes.resize(data_start + SECTION_BYTES, 0);
    bytes[code_start..data_start].fill(0xcc);
    bytes[code_start..code_start + code.len()].copy_from_slice(code);
    bytes[data_start..data_start + data.len()].copy_from_slice(data);
    // Number of sections, size of the image, then the two sizes of the code section.
    bytes[0x86..0x88].copy_from_slice(&2_u16.to_le_bytes());
    bytes[0xd0..0xd4].copy_from_slice(&0x3000_u32.to_le_bytes());
    bytes[0x180..0x184].copy_from_slice(&field(code_bytes));
    bytes[0x188..0x18c].copy_from_slice(&field(code_bytes));
    bytes[0x1a0..0x1a8].copy_from_slice(b".data\0\0\0");
    for (offset, value) in [
        (0x1a8, 0x200_u32),
        (0x1ac, 0x2000),
        (0x1b0, 0x200),
        (0x1c4, DATA_CHARACTERISTICS),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[0x1b4..0x1b8].copy_from_slice(&field(data_start));
    bytes
}

/// PE32 code that pushes the address of each zero-terminated UTF-16 string, restores the stack and returns.
/// The strings together with their terminators must fit in one data section.
#[must_use]
pub fn referenced_wide_strings_image(texts: &[impl AsRef<str>]) -> Vec<u8> {
    let mut code = Vec::new();
    let mut data = Vec::new();
    for text in texts {
        let address = u32::try_from(DATA_ADDRESS).unwrap() + u32::try_from(data.len()).unwrap();
        code.push(0x68);
        code.extend_from_slice(&address.to_le_bytes());
        data.extend(text.as_ref().encode_utf16().flat_map(u16::to_le_bytes));
        data.extend_from_slice(&[0, 0]);
    }
    assert!(
        data.len() <= SECTION_BYTES,
        "strings exceed the data section"
    );
    code.extend(std::iter::repeat_n(0x58, texts.len()));
    code.push(0xc3);
    code_and_data_image(&code, &data)
}

#[cfg(test)]
mod tests {
    use super::code_and_data_image;

    #[test]
    fn the_code_and_the_data_start_their_sections() {
        let image = code_and_data_image(&[0xc3], b"text");
        assert_eq!(image.len(), 0x600);
        assert_eq!(&image[0x200..0x202], &[0xc3, 0xcc]);
        assert_eq!(&image[0x400..0x405], b"text\0");
        let image = code_and_data_image(&[0xc3; 0x201], b"text");
        assert_eq!(image.len(), 0x800);
        assert_eq!(&image[0x400..0x402], &[0xc3, 0xcc]);
        assert_eq!(&image[0x600..0x605], b"text\0");
    }
}
